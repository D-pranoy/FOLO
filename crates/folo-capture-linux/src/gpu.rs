//! The GPU downscale of the DMA-BUF path (ADR-0037 D17): the buffer is
//! imported into EGL as a texture, and one pass of an OpenGL ES 3 fragment
//! shader draws the small picture, with the same area-weighted mean in linear
//! light as `folo_capture_core::color` and the CPU's [`crate::scale`].
//!
//! libEGL is loaded at run time, so building needs no graphics headers, and a
//! machine without it just keeps to shared memory. The context is bound to the
//! thread that made it; a [`GpuDownscaler`] can't leave that thread.
//!
//! The `unsafe` here is the EGL and OpenGL ES FFI (D19).

use std::os::fd::RawFd;
use std::sync::OnceLock;

use glow::HasContext as _;
use khronos_egl as egl;

use crate::scale::PixelLayout;

/// The modifier that stands for "whatever the driver chose".
pub const MODIFIER_INVALID: u64 = 0x00ff_ffff_ffff_ffff;
/// The linear (untiled) layout.
pub const MODIFIER_LINEAR: u64 = 0;

/// `EGL_PLATFORM_SURFACELESS_MESA`
const PLATFORM_SURFACELESS: egl::Enum = 0x31DD;
/// `EGL_OPENGL_ES3_BIT`
const OPENGL_ES3_BIT: egl::Int = 0x40;
/// `EGL_LINUX_DMA_BUF_EXT`
const LINUX_DMA_BUF: egl::Enum = 0x3270;
/// `EGL_LINUX_DRM_FOURCC_EXT`
const LINUX_DRM_FOURCC: usize = 0x3271;
/// Per plane: the attribute names of fd, offset, pitch, modifier low and high.
const PLANE_ATTRIBUTES: [[usize; 5]; 4] = [
    [0x3272, 0x3273, 0x3274, 0x3443, 0x3444],
    [0x3275, 0x3276, 0x3277, 0x3445, 0x3446],
    [0x3278, 0x3279, 0x327A, 0x3447, 0x3448],
    [0x3440, 0x3441, 0x3442, 0x3449, 0x344A],
];

type Egl = egl::DynamicInstance<egl::EGL1_5>;
/// `eglQueryDmaBufModifiersEXT`
type QueryModifiers = extern "system" fn(
    egl::EGLDisplay,
    egl::Int,
    egl::Int,
    *mut u64,
    *mut egl::Boolean,
    *mut egl::Int,
) -> egl::Boolean;
/// `glEGLImageTargetTexture2DOES`
type ImageTargetTexture = extern "system" fn(u32, *const std::ffi::c_void);

/// The DRM fourcc of a layout that can be imported: the 32-bit ones.
#[must_use]
pub const fn drm_fourcc(layout: PixelLayout) -> Option<u32> {
    let name = match layout {
        PixelLayout::Bgrx => *b"XR24",
        PixelLayout::Bgra => *b"AR24",
        PixelLayout::Rgbx => *b"XB24",
        PixelLayout::Rgba => *b"AB24",
        PixelLayout::Rgb | PixelLayout::Bgr => return None,
    };
    Some(u32::from_le_bytes(name))
}

/// One plane of a DMA-BUF. The descriptor stays the caller's.
#[derive(Debug, Clone, Copy)]
pub struct DmaPlane {
    pub fd: RawFd,
    pub offset: u32,
    pub stride: u32,
}

/// A frame in a DMA-BUF, as PipeWire describes it.
#[derive(Debug, Clone)]
pub struct DmaImage {
    pub fourcc: u32,
    pub modifier: u64,
    pub width: u32,
    pub height: u32,
    /// One to four.
    pub planes: Vec<DmaPlane>,
}

const VERTEX_SHADER: &str = r"#version 300 es
void main() {
    vec2 corner = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}
";

// Output row 0 is the first row `glReadPixels` returns, and texel row 0 is the
// first row of the buffer, so nothing is flipped.
const FRAGMENT_SHADER: &str = r"#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;
uniform sampler2D source;
uniform ivec2 src_size;
uniform ivec2 dst_size;
out vec4 colour;

vec3 srgb_to_linear(vec3 encoded) {
    vec3 low = encoded / 12.92;
    vec3 high = pow((encoded + 0.055) / 1.055, vec3(2.4));
    return mix(high, low, step(encoded, vec3(0.04045)));
}

vec3 linear_to_srgb(vec3 light) {
    vec3 low = light * 12.92;
    vec3 high = 1.055 * pow(max(light, vec3(0.0031308)), vec3(1.0 / 2.4)) - 0.055;
    return mix(high, low, step(light, vec3(0.0031308)));
}

void main() {
    vec2 scale = vec2(src_size) / vec2(dst_size);
    vec2 start = floor(gl_FragCoord.xy) * scale;
    vec2 end = start + scale;
    ivec2 first = ivec2(floor(start));
    ivec2 last = min(ivec2(ceil(end)), src_size);
    vec3 sum = vec3(0.0);
    for (int y = first.y; y < last.y; ++y) {
        float weight_y = max(min(end.y, float(y + 1)) - max(start.y, float(y)), 0.0);
        for (int x = first.x; x < last.x; ++x) {
            float weight_x = max(min(end.x, float(x + 1)) - max(start.x, float(x)), 0.0);
            vec3 texel = texelFetch(source, ivec2(x, y), 0).rgb;
            sum += srgb_to_linear(texel) * (weight_x * weight_y);
        }
    }
    vec3 mean = sum / (scale.x * scale.y);
    colour = vec4(linear_to_srgb(clamp(mean, 0.0, 1.0)), 1.0);
}
";

/// The EGL context and the objects of the one pass.
struct Context {
    egl: &'static Egl,
    display: egl::Display,
    handle: egl::Context,
}

impl Drop for Context {
    fn drop(&mut self) {
        // The GL objects go with the context. The display stays initialised:
        // it is shared by everything in the process that asked for it.
        let _ = self.egl.make_current(self.display, None, None, None);
        let _ = self.egl.destroy_context(self.display, self.handle);
    }
}

/// Downscales imported (or uploaded) textures into a small rgb8 picture.
pub struct GpuDownscaler {
    gl: glow::Context,
    program: glow::Program,
    vertex_array: glow::VertexArray,
    source: glow::Texture,
    target: glow::Texture,
    framebuffer: glow::Framebuffer,
    /// The size `target` has storage for, and so the size of the last draw.
    size: (u32, u32),
    largest_side: u32,
    image_target: Option<ImageTargetTexture>,
    modifiers: Option<QueryModifiers>,
    /// Whether the driver imports DMA-BUF at all.
    imports: bool,
    // Last, so the GL handles above are gone before the context is.
    context: Context,
}

/// libEGL, loaded once and never unloaded: drivers don't all survive it.
#[allow(unsafe_code)] // loading a library
fn library() -> Result<&'static Egl, String> {
    static LIBRARY: OnceLock<Result<Egl, String>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            // SAFETY: libEGL is the system's EGL library; loading it runs only
            // its own initialisers.
            unsafe { Egl::load_required() }.map_err(|e| format!("can't load libEGL: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Loads libEGL and makes a surfaceless OpenGL ES 3 context current.
#[allow(unsafe_code)] // EGL calls that take raw values
fn context() -> Result<Context, String> {
    let egl = library()?;
    // The default display is the compositor's GPU on a Wayland session. Without
    // a session (a test machine) Mesa's surfaceless platform still renders.
    let default = || {
        // SAFETY: EGL_DEFAULT_DISPLAY is a valid native display.
        unsafe { egl.get_display(egl::DEFAULT_DISPLAY) }
    };
    let surfaceless = || {
        // SAFETY: the surfaceless platform takes EGL_DEFAULT_DISPLAY, and the
        // attribute list is terminated.
        unsafe {
            egl.get_platform_display(
                PLATFORM_SURFACELESS,
                egl::DEFAULT_DISPLAY,
                &[egl::ATTRIB_NONE],
            )
        }
        .ok()
    };
    let display = default()
        .filter(|display| egl.initialize(*display).is_ok())
        .or_else(|| surfaceless().filter(|display| egl.initialize(*display).is_ok()))
        .ok_or("EGL has no usable display")?;
    let failed = |what: &str, error: egl::Error| format!("EGL: {what}: {error}");
    egl.bind_api(egl::OPENGL_ES_API)
        .map_err(|e| failed("binding OpenGL ES", e))?;
    let config = egl
        .choose_first_config(
            display,
            &[
                egl::RENDERABLE_TYPE,
                OPENGL_ES3_BIT,
                // Any surface type: nothing is drawn to a surface.
                egl::SURFACE_TYPE,
                0,
                egl::NONE,
            ],
        )
        .map_err(|e| failed("choosing a config", e))?
        .ok_or("EGL has no OpenGL ES 3 config")?;
    let context = egl
        .create_context(
            display,
            config,
            None,
            &[egl::CONTEXT_MAJOR_VERSION, 3, egl::NONE],
        )
        .map_err(|e| failed("creating a context", e))?;
    if let Err(error) = egl.make_current(display, None, None, Some(context)) {
        let _ = egl.destroy_context(display, context);
        return Err(failed(
            "making the context current without a surface",
            error,
        ));
    }
    Ok(Context {
        egl,
        display,
        handle: context,
    })
}

impl GpuDownscaler {
    /// A context and the downscaling pass, on the calling thread.
    ///
    /// # Errors
    ///
    /// A message when there is no EGL with OpenGL ES 3, or the shader doesn't
    /// build.
    #[allow(unsafe_code)] // GL calls, and turning EGL's extension addresses into functions
    pub fn new() -> Result<Self, String> {
        let context = context()?;
        let egl = context.egl;
        let extensions = egl
            .query_string(Some(context.display), egl::EXTENSIONS)
            .map_err(|e| format!("EGL: listing extensions: {e}"))?
            .to_string_lossy()
            .into_owned();
        let has = |name: &str| extensions.split(' ').any(|extension| extension == name);
        // SAFETY: the loader returns EGL's own addresses for the names GL asks
        // for, valid for the context that is current on this thread.
        let gl = unsafe {
            glow::Context::from_loader_function(|name| {
                egl.get_proc_address(name)
                    .map_or(std::ptr::null(), |function| function as *const _)
            })
        };
        let image_target = egl
            .get_proc_address("glEGLImageTargetTexture2DOES")
            // SAFETY: GL_OES_EGL_image defines this name with this signature.
            .map(|function| unsafe {
                std::mem::transmute::<extern "system" fn(), ImageTargetTexture>(function)
            });
        let modifiers = has("EGL_EXT_image_dma_buf_import_modifiers")
            .then(|| egl.get_proc_address("eglQueryDmaBufModifiersEXT"))
            .flatten()
            // SAFETY: the extension that was just checked defines this name
            // with this signature.
            .map(|function| unsafe {
                std::mem::transmute::<extern "system" fn(), QueryModifiers>(function)
            });
        let imports = has("EGL_EXT_image_dma_buf_import") && image_target.is_some();
        // SAFETY: the context is current, and every object passed to a call was
        // made by this context.
        unsafe {
            let program = program(&gl)?;
            let vertex_array = gl.create_vertex_array()?;
            let source = gl.create_texture()?;
            let target = gl.create_texture()?;
            let framebuffer = gl.create_framebuffer()?;
            let largest_side =
                u32::try_from(gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE)).unwrap_or(0);
            // A texture with the default filter needs mipmaps to be complete.
            gl.bind_texture(glow::TEXTURE_2D, Some(source));
            for filter in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, filter, glow::NEAREST.cast_signed());
            }
            Ok(Self {
                gl,
                program,
                vertex_array,
                source,
                target,
                framebuffer,
                size: (0, 0),
                largest_side,
                image_target,
                modifiers,
                imports,
                context,
            })
        }
    }

    /// The modifiers a DMA-BUF of `fourcc` can have and still be sampled as a
    /// plain 2D texture. Empty when the driver can't import DMA-BUF.
    #[must_use]
    pub fn modifiers(&self, fourcc: u32) -> Vec<u64> {
        if !self.imports {
            return Vec::new();
        }
        let mut usable = Vec::new();
        if let (Some(query), Ok(format)) = (self.modifiers, egl::Int::try_from(fourcc)) {
            let display = self.context.display.as_ptr();
            let mut count = 0;
            let none = std::ptr::null_mut();
            if query(
                display,
                format,
                0,
                none,
                std::ptr::null_mut(),
                &raw mut count,
            ) == egl::TRUE
            {
                let room = usize::try_from(count).unwrap_or(0);
                let mut modifiers = vec![0_u64; room];
                let mut external_only = vec![egl::FALSE; room];
                if query(
                    display,
                    format,
                    count,
                    modifiers.as_mut_ptr(),
                    external_only.as_mut_ptr(),
                    &raw mut count,
                ) == egl::TRUE
                {
                    modifiers.truncate(usize::try_from(count).unwrap_or(0));
                    usable.extend(
                        modifiers
                            .into_iter()
                            .zip(external_only)
                            .filter(|(_, external)| *external == egl::FALSE)
                            .map(|(modifier, _)| modifier),
                    );
                }
            }
        }
        // The implicit modifier: the driver knows the layout of its own buffers.
        usable.push(MODIFIER_INVALID);
        usable
    }

    /// Imports the buffer and draws it downscaled to `width × height`. The
    /// GPU has finished reading the buffer when this returns.
    ///
    /// # Errors
    ///
    /// A message when the driver doesn't take the buffer.
    #[allow(unsafe_code)] // eglCreateImage and binding the image to a texture
    pub fn draw_dmabuf(&mut self, image: &DmaImage, output: (u32, u32)) -> Result<(), String> {
        let Some(image_target) = self.image_target.filter(|_| self.imports) else {
            return Err("this driver can't import DMA-BUF".to_owned());
        };
        if image.planes.is_empty() || image.planes.len() > PLANE_ATTRIBUTES.len() {
            return Err(format!("a buffer of {} planes", image.planes.len()));
        }
        self.check_size((image.width, image.height))?;
        let mut attributes: Vec<egl::Attrib> = vec![
            egl::WIDTH as usize,
            image.width as usize,
            egl::HEIGHT as usize,
            image.height as usize,
            LINUX_DRM_FOURCC,
            image.fourcc as usize,
        ];
        for (plane, names) in image.planes.iter().zip(PLANE_ATTRIBUTES) {
            let [fd, offset, pitch, low, high] = names;
            let descriptor = usize::try_from(plane.fd).map_err(|_| "a plane without a file")?;
            attributes.extend([
                fd,
                descriptor,
                offset,
                plane.offset as usize,
                pitch,
                plane.stride as usize,
            ]);
            if image.modifier != MODIFIER_INVALID {
                // The two halves of the 64-bit modifier.
                #[allow(clippy::cast_possible_truncation)]
                let halves = [
                    image.modifier as u32 as usize,
                    (image.modifier >> 32) as u32 as usize,
                ];
                attributes.extend([low, halves[0], high, halves[1]]);
            }
        }
        attributes.push(egl::ATTRIB_NONE);
        let egl = &self.context.egl;
        // SAFETY: a DMA-BUF image takes no context and no client buffer (both
        // null); the attribute list is terminated, and EGL checks the planes
        // against the descriptors, which the caller keeps open for this call.
        let imported = unsafe {
            egl.create_image(
                self.context.display,
                egl::Context::from_ptr(egl::NO_CONTEXT),
                LINUX_DMA_BUF,
                egl::ClientBuffer::from_ptr(std::ptr::null_mut()),
                &attributes,
            )
        }
        .map_err(|e| format!("EGL: importing the DMA-BUF: {e}"))?;
        // SAFETY: the context is current; `source` is bound to TEXTURE_2D when
        // the image becomes its storage, and the image is live.
        let drawn = unsafe {
            let gl = &self.gl;
            while gl.get_error() != glow::NO_ERROR {}
            gl.bind_texture(glow::TEXTURE_2D, Some(self.source));
            image_target(glow::TEXTURE_2D, imported.as_ptr());
            match gl.get_error() {
                glow::NO_ERROR => self.draw((image.width, image.height), output),
                error => Err(format!("OpenGL ES: the imported image: error {error:#x}")),
            }
        };
        // The texture keeps the storage alive until it gets another.
        let _ = self
            .context
            .egl
            .destroy_image(self.context.display, imported);
        drawn
    }

    /// Uploads `rgba` (tightly packed, first row first) and draws it downscaled:
    /// the same pass as for a DMA-BUF, for tests of the shader.
    ///
    /// # Errors
    ///
    /// A message when the sizes don't fit the pixels or the GPU.
    #[allow(unsafe_code)] // uploading a texture
    pub fn draw_pixels(
        &mut self,
        rgba: &[u8],
        input: (u32, u32),
        output: (u32, u32),
    ) -> Result<(), String> {
        self.check_size(input)?;
        if rgba.len() != input.0 as usize * input.1 as usize * 4 {
            return Err("the pixels aren't the size given".to_owned());
        }
        // SAFETY: the context is current, and `rgba` holds exactly the bytes of
        // a `width × height` RGBA picture, checked above.
        unsafe {
            let gl = &self.gl;
            gl.bind_texture(glow::TEXTURE_2D, Some(self.source));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8.cast_signed(),
                input.0.cast_signed(),
                input.1.cast_signed(),
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(rgba)),
            );
            self.draw(input, output)
        }
    }

    /// The last drawn picture as sRGB rgb8, row-major.
    ///
    /// # Errors
    ///
    /// A message when nothing was drawn or the read fails.
    #[allow(unsafe_code)] // glReadPixels
    pub fn read(&mut self) -> Result<Vec<u8>, String> {
        let (width, height) = self.size;
        if width == 0 {
            return Err("nothing was drawn".to_owned());
        }
        let mut rgba = vec![0; width as usize * height as usize * 4];
        // SAFETY: the context is current, and `rgba` is exactly the size of the
        // RGBA rows that are read, whose stride is a multiple of 4.
        unsafe {
            let gl = &self.gl;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer));
            gl.read_pixels(
                0,
                0,
                width.cast_signed(),
                height.cast_signed(),
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut rgba)),
            );
            match gl.get_error() {
                glow::NO_ERROR => {}
                error => return Err(format!("OpenGL ES: reading the picture: error {error:#x}")),
            }
        }
        Ok(rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|[red, green, blue, _]| [*red, *green, *blue])
            .collect())
    }

    fn check_size(&self, (width, height): (u32, u32)) -> Result<(), String> {
        let fits = |side| side > 0 && side <= self.largest_side;
        if fits(width) && fits(height) {
            Ok(())
        } else {
            Err(format!("the GPU can't hold a {width} × {height} texture"))
        }
    }

    /// The pass itself, with the source texture bound and filled.
    ///
    /// # Safety
    ///
    /// The context must be current on this thread.
    #[allow(unsafe_code)] // GL calls
    unsafe fn draw(&mut self, input: (u32, u32), output: (u32, u32)) -> Result<(), String> {
        self.check_size(output)?;
        let gl = &self.gl;
        let (width, height) = (output.0.cast_signed(), output.1.cast_signed());
        // SAFETY: the caller keeps the context current; every object was made
        // by it, and the source and target are different textures.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer));
            if self.size != output {
                gl.bind_texture(glow::TEXTURE_2D, Some(self.target));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8.cast_signed(),
                    width,
                    height,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(self.target),
                    0,
                );
                if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                    return Err("OpenGL ES: the picture's framebuffer is incomplete".to_owned());
                }
                self.size = output;
            }
            gl.bind_texture(glow::TEXTURE_2D, Some(self.source));
            gl.use_program(Some(self.program));
            let uniform = |name| gl.get_uniform_location(self.program, name);
            gl.uniform_1_i32(uniform("source").as_ref(), 0);
            gl.uniform_2_i32(
                uniform("src_size").as_ref(),
                input.0.cast_signed(),
                input.1.cast_signed(),
            );
            gl.uniform_2_i32(uniform("dst_size").as_ref(), width, height);
            gl.bind_vertex_array(Some(self.vertex_array));
            gl.viewport(0, 0, width, height);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            // The buffer goes back to the compositor after this.
            gl.finish();
            match gl.get_error() {
                glow::NO_ERROR => Ok(()),
                error => Err(format!("OpenGL ES: downscaling: error {error:#x}")),
            }
        }
    }
}

/// Compiles and links the pass.
///
/// # Safety
///
/// The context of `gl` must be current on this thread.
#[allow(unsafe_code)] // GL calls
unsafe fn program(gl: &glow::Context) -> Result<glow::Program, String> {
    // SAFETY: the caller keeps the context current; the shaders and the program
    // are made and used by it only.
    unsafe {
        let program = gl.create_program()?;
        for (kind, source) in [
            (glow::VERTEX_SHADER, VERTEX_SHADER),
            (glow::FRAGMENT_SHADER, FRAGMENT_SHADER),
        ] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, source);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(format!(
                    "OpenGL ES: the shader didn't compile: {}",
                    gl.get_shader_info_log(shader)
                ));
            }
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(format!(
                "OpenGL ES: the shader didn't link: {}",
                gl.get_program_info_log(program)
            ));
        }
        Ok(program)
    }
}
