//! The GPU downscale of the DMA-BUF path against the core's colour reference,
//! on whatever EGL the machine has (Mesa's software renderer in CI). The
//! import of a real DMA-BUF uses a `udmabuf`, where the machine and the driver
//! have it. Nothing of the screen is captured.
#![cfg(target_os = "linux")]
#![allow(unsafe_code)] // making a udmabuf

use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};

use folo_capture_core::color::downscale;
use folo_capture_linux::gpu::{DmaImage, DmaPlane, GpuDownscaler, MODIFIER_LINEAR, drm_fourcc};
use folo_capture_linux::scale::PixelLayout;

/// Set by CI: a missing EGL is then a failure, not a skip.
const REQUIRED_VARIABLE: &str = "FOLO_EGL_TESTS";

fn gpu() -> Option<GpuDownscaler> {
    match GpuDownscaler::new() {
        Ok(gpu) => Some(gpu),
        Err(why) => {
            let required = std::env::var(REQUIRED_VARIABLE).is_ok_and(|value| value == "1");
            assert!(!required, "{REQUIRED_VARIABLE}=1 but {why}");
            eprintln!("skipped: {why}");
            None
        }
    }
}

/// A picture with detail in every channel, so weights and order both show.
fn pattern(width: u32, height: u32) -> Vec<[u8; 3]> {
    (0..height)
        .flat_map(|y| {
            (0..width).map(move |x| {
                [
                    u8::try_from((x * 7 + y * 3) % 256).unwrap(),
                    u8::try_from((x * 2 + y * 11) % 256).unwrap(),
                    if (x + y) % 2 == 0 { 255 } else { 0 },
                ]
            })
        })
        .collect()
}

/// The core's reference, as rgb8 bytes.
fn reference(pixels: &[[u8; 3]], input: (u32, u32), output: (u32, u32)) -> Vec<u8> {
    let rgb: Vec<u8> = pixels.iter().flatten().copied().collect();
    downscale(
        &rgb,
        input.0 as usize,
        input.1 as usize,
        output.0 as usize,
        output.1 as usize,
    )
    .unwrap()
}

fn assert_within_one_level(picture: &[u8], expected: &[u8]) {
    assert_eq!(picture.len(), expected.len());
    for (at, (got, want)) in picture.iter().zip(expected).enumerate() {
        assert!(
            got.abs_diff(*want) <= 1,
            "byte {at}: {got}, expected {want}"
        );
    }
}

#[test]
fn the_shader_matches_the_colour_reference() {
    let Some(mut gpu) = gpu() else { return };
    for (input, output) in [
        ((64, 36), (16, 9)),
        ((101, 57), (48, 27)),
        ((1920, 1080), (480, 270)),
        ((5, 4), (5, 4)),
    ] {
        let pixels = pattern(input.0, input.1);
        let rgba: Vec<u8> = pixels
            .iter()
            .flat_map(|[r, g, b]| [*r, *g, *b, 0])
            .collect();
        gpu.draw_pixels(&rgba, input, output).unwrap();
        assert_within_one_level(&gpu.read().unwrap(), &reference(&pixels, input, output));
    }
}

#[test]
fn only_32_bit_layouts_have_a_drm_format() {
    assert_eq!(drm_fourcc(PixelLayout::Bgrx), Some(0x3432_5258));
    assert_eq!(drm_fourcc(PixelLayout::Rgb), None);
    assert_eq!(drm_fourcc(PixelLayout::Bgr), None);
}

/// A DMA-BUF holding `bytes`, made from sealed memory through `/dev/udmabuf`.
fn udmabuf(bytes: &[u8]) -> std::io::Result<OwnedFd> {
    /// `struct udmabuf_create`
    #[repr(C)]
    struct Create {
        memfd: u32,
        flags: u32,
        offset: u64,
        size: u64,
    }
    /// `_IOW('u', 0x42, struct udmabuf_create)`
    const UDMABUF_CREATE: libc::c_ulong = 0x4018_7542;
    let device = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/udmabuf")?;
    let checked = |result: libc::c_int| {
        if result < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(result)
        }
    };
    // SAFETY: the name is a NUL-terminated literal.
    let memory =
        checked(unsafe { libc::memfd_create(c"folo-test".as_ptr(), libc::MFD_ALLOW_SEALING) })?;
    // SAFETY: the descriptor was just made and nothing else owns it.
    let mut memory = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(memory) });
    std::io::Write::write_all(&mut memory, bytes)?;
    // udmabuf takes whole pages.
    let size = bytes.len().next_multiple_of(1 << 16);
    memory.set_len(size as u64)?;
    // SAFETY: adding a seal to a memfd that this function owns.
    checked(unsafe { libc::fcntl(memory.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_SHRINK) })?;
    let create = Create {
        memfd: u32::try_from(memory.as_raw_fd()).unwrap(),
        flags: 0,
        offset: 0,
        size: size as u64,
    };
    // SAFETY: the request number matches `Create`, which the kernel only reads.
    let buffer =
        checked(unsafe { libc::ioctl(device.as_raw_fd(), UDMABUF_CREATE, &raw const create) })?;
    // SAFETY: the ioctl returned a new descriptor that nothing else owns.
    Ok(unsafe { OwnedFd::from_raw_fd(buffer) })
}

#[test]
fn an_imported_dma_buf_is_downscaled() {
    let Some(mut gpu) = gpu() else { return };
    let fourcc = drm_fourcc(PixelLayout::Bgrx).unwrap();
    let modifiers = gpu.modifiers(fourcc);
    if !modifiers.contains(&MODIFIER_LINEAR) {
        eprintln!("skipped: the driver imports no linear DMA-BUF ({modifiers:?})");
        return;
    }
    // 64 pixels of 4 bytes and padding, as a stride that isn't the width.
    let (input, output, stride) = ((64_u32, 36_u32), (16_u32, 9_u32), 512_u32);
    let pixels = pattern(input.0, input.1);
    let mut bytes = vec![0; (stride * input.1) as usize];
    for (at, [r, g, b]) in pixels.iter().enumerate() {
        let at = u32::try_from(at).unwrap();
        let start = ((at / input.0) * stride + (at % input.0) * 4) as usize;
        bytes[start..start + 4].copy_from_slice(&[*b, *g, *r, 0]);
    }
    let buffer = match udmabuf(&bytes) {
        Ok(buffer) => buffer,
        Err(why) => {
            eprintln!("skipped: no udmabuf: {why}");
            return;
        }
    };
    let image = DmaImage {
        fourcc,
        modifier: MODIFIER_LINEAR,
        width: input.0,
        height: input.1,
        planes: vec![DmaPlane {
            fd: buffer.as_raw_fd(),
            offset: 0,
            stride,
        }],
    };
    gpu.draw_dmabuf(&image, output).unwrap();
    assert_within_one_level(&gpu.read().unwrap(), &reference(&pixels, input, output));
    eprintln!("imported a DMA-BUF");
}
