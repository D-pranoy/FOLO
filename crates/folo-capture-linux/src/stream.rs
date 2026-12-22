//! The PipeWire side: a stream that consumes the portal's node over the
//! file descriptor the portal opened (ADR-0037 D17). Its callbacks copy a
//! shared-memory buffer into the hand-over, or wait while the scaling thread
//! draws a DMA-BUF on the GPU.
//!
//! When the GPU can import DMA-BUF, the formats are offered first with the
//! modifiers it takes and then without any, so the compositor picks DMA-BUF
//! where it can and shared memory otherwise. A buffer the GPU then refuses
//! renegotiates the stream to shared memory.
//!
//! The stream connects without `RT_PROCESS`, so `process` runs on the main
//! loop, as `param_changed` and `state_changed` do, and may wait for the
//! scaling thread. What the callbacks share is still behind locks, as the
//! crate's listener asks.

use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use folo_capture_core::error::CaptureError;
use pipewire as pw;
use pw::properties::properties;
use pw::spa;
use pw::spa::param::video::{VideoFormat, VideoInfoRaw};
use pw::stream::{StreamBox, StreamFlags, StreamState};
use spa::pod::{ChoiceValue, Object, Pod, Property, PropertyFlags, Value};
use spa::utils::{Choice, ChoiceEnum, ChoiceFlags};
use tokio::sync::mpsc::UnboundedSender;

use crate::gpu::{self, DmaImage, DmaPlane, GpuDownscaler};
use crate::handoff::Handoff;
use crate::scale::PixelLayout;
use crate::shared::Shared;
use crate::sink::{self, FrameSink};

/// The largest screen the stream is offered, per side.
const LARGEST_SIDE: u32 = 16_384;
/// The size the offer names as its default, as PipeWire's examples do.
const DEFAULT_SIZE: (u32, u32) = (1920, 1080);
/// The formats offered for DMA-BUF: the 32-bit ones.
const DMA_FORMATS: [VideoFormat; 4] = [
    VideoFormat::BGRx,
    VideoFormat::BGRA,
    VideoFormat::RGBx,
    VideoFormat::RGBA,
];

/// The formats the GPU imports, each with its modifiers.
type DmaOffer = Vec<(VideoFormat, Vec<u64>)>;

/// What the stream threads tell the session worker.
#[derive(Debug)]
pub enum StreamEvent {
    /// The stream is running: buffers will come.
    Streaming,
    /// The stream is over, with the reason. Not sent after a stop request.
    Ended(String),
}

/// The stream's threads, to stop and join.
pub struct StreamHandle {
    stop: pw::channel::Sender<()>,
    stream_thread: Option<JoinHandle<()>>,
    scaling_thread: Option<JoinHandle<()>>,
    handoff: Arc<Handoff>,
}

// Dropping the handle stops the stream's loop and the scaling thread and waits
// for both, so no path out of the session can leave them running.
impl Drop for StreamHandle {
    fn drop(&mut self) {
        // If the loop is already gone, there is nothing left to stop.
        let _ = self.stop.send(());
        if let Some(thread) = self.stream_thread.take() {
            let _ = thread.join();
        }
        self.handoff.close();
        if let Some(thread) = self.scaling_thread.take() {
            let _ = thread.join();
        }
    }
}

/// Starts the threads for the portal's node.
///
/// # Errors
///
/// [`CaptureError::Failed`] when a thread can't be started.
pub fn spawn(
    remote: OwnedFd,
    node_id: u32,
    shared: &Arc<Shared>,
    events: &UnboundedSender<StreamEvent>,
) -> Result<StreamHandle, CaptureError> {
    let handoff = Arc::new(Handoff::default());
    let (offer_sender, offer_receiver) = std::sync::mpsc::channel();
    let unstarted = |what: &str, error: std::io::Error| {
        CaptureError::Failed(format!("can't start the {what} thread: {error}"))
    };
    let scaling_thread = thread::Builder::new()
        .name("folo-capture-scale".to_owned())
        .spawn({
            let (handoff, events) = (Arc::clone(&handoff), events.clone());
            let sink = FrameSink::new(Arc::clone(shared));
            let log = shared.log;
            move || {
                // The GPU context belongs to this thread. Without one the
                // stream is offered shared memory only.
                let _close = sink::CloseOnDrop::new(&handoff, &events);
                let gpu = GpuDownscaler::new()
                    .map_err(|why| {
                        log(
                            true,
                            &format!("frames come in shared memory: no GPU: {why}"),
                        );
                    })
                    .ok();
                let offer = gpu.as_ref().map(dma_offer).unwrap_or_default();
                if gpu.is_some() && offer.is_empty() {
                    log(
                        false,
                        "frames come in shared memory: the GPU imports no DMA-BUF",
                    );
                }
                let _ = offer_sender.send(offer);
                sink::run(&handoff, sink, gpu, &events);
            }
        })
        .map_err(|error| unstarted("scaling", error))?;
    let (stop, stop_receiver) = pw::channel::channel::<()>();
    // An empty offer if the thread died before it could say.
    let dma = offer_receiver.recv().unwrap_or_default();
    let arguments = Arguments {
        dma,
        remote,
        node_id,
        rate_hz: shared.target().rate_hz,
        shared: Arc::clone(shared),
        handoff: Arc::clone(&handoff),
        events: events.clone(),
    };
    let stream_events = events.clone();
    let stream_thread = thread::Builder::new()
        .name("folo-capture-pipewire".to_owned())
        .spawn(move || {
            if let Err(error) = run(arguments, stop_receiver) {
                let _ = stream_events.send(StreamEvent::Ended(error));
            }
        });
    match stream_thread {
        Ok(stream_thread) => Ok(StreamHandle {
            stop,
            stream_thread: Some(stream_thread),
            scaling_thread: Some(scaling_thread),
            handoff,
        }),
        Err(error) => {
            handoff.close();
            let _ = scaling_thread.join();
            Err(unstarted("PipeWire", error))
        }
    }
}

struct Arguments {
    dma: DmaOffer,
    remote: OwnedFd,
    node_id: u32,
    rate_hz: f64,
    shared: Arc<Shared>,
    handoff: Arc<Handoff>,
    events: UnboundedSender<StreamEvent>,
}

fn dma_offer(gpu: &GpuDownscaler) -> DmaOffer {
    DMA_FORMATS
        .into_iter()
        .filter_map(|format| {
            let modifiers = gpu.modifiers(gpu::drm_fourcc(layout_of(format)?)?);
            (!modifiers.is_empty()).then_some((format, modifiers))
        })
        .collect()
}

/// What the compositor settled on.
#[derive(Debug, Default, Clone, Copy)]
struct Negotiated {
    layout: Option<PixelLayout>,
    /// The DMA-BUF modifier, when the stream is on DMA-BUF.
    modifier: Option<u64>,
    width: u32,
    height: u32,
}

fn layout_of(format: VideoFormat) -> Option<PixelLayout> {
    [
        (VideoFormat::BGRx, PixelLayout::Bgrx),
        (VideoFormat::BGRA, PixelLayout::Bgra),
        (VideoFormat::RGBx, PixelLayout::Rgbx),
        (VideoFormat::RGBA, PixelLayout::Rgba),
        (VideoFormat::RGB, PixelLayout::Rgb),
        (VideoFormat::BGR, PixelLayout::Bgr),
    ]
    .into_iter()
    .find_map(|(spa_format, layout)| (spa_format == format).then_some(layout))
}

fn run(arguments: Arguments, stop: pw::channel::Receiver<()>) -> Result<(), String> {
    let Arguments {
        dma,
        remote,
        node_id,
        rate_hz,
        shared,
        handoff,
        events,
    } = arguments;
    let failed = |what: &str, error: pw::Error| format!("PipeWire: {what}: {error}");
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(|e| failed("main loop", e))?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(|e| failed("context", e))?;
    let core = context
        .connect_fd_rc(remote, None)
        .map_err(|e| failed("connecting to the portal's remote", e))?;
    let _core_listener = core
        .add_listener_local()
        .error({
            let events = events.clone();
            let mainloop = mainloop.clone();
            move |id, _sequence, result, message| {
                // Errors of the core itself (id 0) mean the connection is gone.
                if id == 0 {
                    let _ = events.send(StreamEvent::Ended(format!(
                        "the PipeWire connection failed ({result}): {message}"
                    )));
                    mainloop.quit();
                }
            }
        })
        .register();
    let stream = StreamBox::new(
        &core,
        "folo-capture",
        properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )
    .map_err(|e| failed("stream", e))?;
    let shm_offer = format_offer(rate_hz)?;
    let offers = dma
        .iter()
        .map(|(format, modifiers)| dma_format_offer(rate_hz, *format, modifiers))
        .chain([Ok(shm_offer.clone())])
        .collect::<Result<Vec<_>, _>>()?;
    let _listener = register_callbacks(&stream, shared, handoff, events, &mainloop, shm_offer)?;
    let mut params = offers
        .iter()
        .map(|offer| Pod::from_bytes(offer).ok_or("PipeWire: the format offer is not a pod"))
        .collect::<Result<Vec<_>, _>>()?;
    stream
        .connect(
            spa::utils::Direction::Input,
            Some(node_id),
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
            &mut params,
        )
        .map_err(|e| failed("connecting the stream", e))?;
    let _stop = stop.attach(mainloop.loop_(), {
        let mainloop = mainloop.clone();
        move |()| mainloop.quit()
    });
    mainloop.run();
    Ok(())
}

fn register_callbacks(
    stream: &StreamBox<'_>,
    shared: Arc<Shared>,
    handoff: Arc<Handoff>,
    events: UnboundedSender<StreamEvent>,
    mainloop: &pw::main_loop::MainLoopRc,
    shm_offer: Vec<u8>,
) -> Result<pw::stream::StreamListener<()>, String> {
    let negotiated = Arc::new(Mutex::new(Negotiated::default()));
    let unreadable = Arc::new(AtomicBool::new(false));
    // Set once the GPU refused a buffer and shared memory was asked for.
    let refused = AtomicBool::new(false);
    let (state_events, quit) = (events.clone(), mainloop.clone());
    let format_state = Arc::clone(&negotiated);
    stream
        .add_local_listener::<()>()
        .state_changed(move |_, (), _old, new| match new {
            StreamState::Streaming => {
                let _ = state_events.send(StreamEvent::Streaming);
            }
            StreamState::Error(reason) => {
                let _ = state_events.send(StreamEvent::Ended(format!(
                    "the PipeWire stream failed: {reason}"
                )));
                quit.quit();
            }
            _ => {}
        })
        .param_changed(move |stream, (), id, param| {
            on_format(stream, &format_state, &shared, id, param);
        })
        .process(move |stream, ()| {
            if on_buffer(stream, &negotiated, &handoff, &unreadable, &events)
                && !refused.swap(true, Ordering::Relaxed)
                && let Some(pod) = Pod::from_bytes(&shm_offer)
            {
                // Without the modifiers the compositor sends shared memory. A
                // compositor that can't ends the stream with its error.
                let _ = stream.update_params(&mut [pod]);
            }
        })
        .register()
        .map_err(|error| format!("PipeWire: registering the stream's callbacks: {error}"))
}

/// The compositor settled on a format: remember its layout and size, and
/// say which buffers the agent can read.
fn on_format(
    stream: &pw::stream::Stream,
    negotiated: &Mutex<Negotiated>,
    shared: &Shared,
    id: u32,
    param: Option<&Pod>,
) {
    let Some(param) = param else { return };
    if id != spa::param::ParamType::Format.as_raw() {
        return;
    }
    let is_raw_video =
        spa::param::format_utils::parse_format(param).is_ok_and(|(kind, subtype)| {
            kind == spa::param::format::MediaType::Video
                && subtype == spa::param::format::MediaSubtype::Raw
        });
    let mut format = VideoInfoRaw::default();
    if !is_raw_video || format.parse(param).is_err() {
        return;
    }
    let size = format.size();
    let layout = layout_of(format.format());
    let dma = param.as_object().is_ok_and(|object| {
        object
            .find_prop(spa::utils::Id(
                spa::param::format::FormatProperties::VideoModifier.as_raw(),
            ))
            .is_some()
    });
    let modifier = dma.then(|| format.modifier());
    *negotiated.lock().unwrap_or_else(PoisonError::into_inner) = Negotiated {
        layout,
        modifier,
        width: size.width,
        height: size.height,
    };
    shared.set_screen_size((size.width, size.height));
    let path = if dma { "DMA-BUF" } else { "shared memory" };
    (shared.log)(
        false,
        &format!("frames come in {path}, {} × {}", size.width, size.height),
    );
    if let Some(layout) = layout
        && let Ok(offer) = if dma {
            dma_buffer_offer()
        } else {
            buffer_offer(size.width, size.height, layout)
        }
        && let Some(pod) = Pod::from_bytes(&offer)
    {
        // A refused update leaves the compositor's own buffers, which is fine.
        let _ = stream.update_params(&mut [pod]);
    }
}

/// A buffer is ready: copy it into the hand-over, or have it drawn, and give
/// it back. `true` when the GPU didn't take a DMA-BUF.
fn on_buffer(
    stream: &pw::stream::Stream,
    negotiated: &Mutex<Negotiated>,
    handoff: &Handoff,
    unreadable: &AtomicBool,
    events: &UnboundedSender<StreamEvent>,
) -> bool {
    let Some(mut buffer) = stream.dequeue_buffer() else {
        return false;
    };
    let format = *negotiated.lock().unwrap_or_else(PoisonError::into_inner);
    let datas = buffer.datas_mut();
    let dma = datas
        .first()
        .is_some_and(|plane| plane.type_() == spa::buffer::DataType::DmaBuf);
    let planes = if dma {
        datas
            .iter()
            .map(|plane| DmaPlane {
                fd: plane.fd(),
                offset: plane.chunk().offset(),
                stride: u32::try_from(plane.chunk().stride()).unwrap_or(0),
            })
            .collect()
    } else {
        Vec::new()
    };
    let Some(plane) = datas.first_mut() else {
        return false;
    };
    let (used, stride, offset) = {
        let chunk = plane.chunk();
        (
            chunk.size() as usize,
            usize::try_from(chunk.stride()).unwrap_or(0),
            chunk.offset() as usize,
        )
    };
    // An empty shared-memory buffer says only the cursor moved, which isn't
    // part of the stream. A DMA-BUF chunk may give no size at all, so there
    // only the corrupted flag counts.
    if (!dma && used == 0)
        || plane
            .chunk()
            .flags()
            .contains(spa::buffer::ChunkFlags::CORRUPTED)
    {
        return false;
    }
    let Some(layout) = format.layout else {
        return false;
    };
    if dma {
        // The buffer stays dequeued until the GPU has read it.
        let (Some(modifier), Some(fourcc)) = (format.modifier, gpu::drm_fourcc(layout)) else {
            return true;
        };
        return !handoff.import(DmaImage {
            fourcc,
            modifier,
            width: format.width,
            height: format.height,
            planes,
        });
    }
    let (width, height) = (format.width as usize, format.height as usize);
    // A plane that can't be mapped is one the agent can't read.
    let Some(bytes) = plane.data() else {
        if !unreadable.swap(true, Ordering::Relaxed) {
            let _ = events.send(StreamEvent::Ended(
                "the compositor sent buffers this agent can't map".to_owned(),
            ));
        }
        return false;
    };
    let stride = if stride == 0 {
        width * layout.bytes_per_pixel()
    } else {
        stride
    };
    if width == 0 || height == 0 || stride < width * layout.bytes_per_pixel() {
        return false;
    }
    let needed = (height - 1) * stride + width * layout.bytes_per_pixel();
    // A chunk shorter than the picture is a partial write: show the last whole one.
    if used < needed {
        return false;
    }
    if let Some(pixels) = bytes.get(offset..offset + needed) {
        handoff.put(layout, (width, height), stride, pixels);
    }
    false
}

/// The formats the agent takes in shared memory, as the stream's `EnumFormat`: opaque 8-bit
/// colour in the usual byte orders, any size, at most `rate_hz` frames a
/// second. No modifier is named, so this asks for shared memory.
fn format_offer(rate_hz: f64) -> Result<Vec<u8>, String> {
    // The rate is 1 to 60 (CaptureRequest::validate), so the cast is exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rate = rate_hz.clamp(1.0, 60.0).round() as u32;
    let object = spa::pod::object!(
        spa::utils::SpaTypes::ObjectParamFormat,
        spa::param::ParamType::EnumFormat,
        spa::pod::property!(
            spa::param::format::FormatProperties::MediaType,
            Id,
            spa::param::format::MediaType::Video
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::MediaSubtype,
            Id,
            spa::param::format::MediaSubtype::Raw
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRx,
            VideoFormat::BGRx,
            VideoFormat::BGRA,
            VideoFormat::RGBx,
            VideoFormat::RGBA,
            VideoFormat::RGB,
            VideoFormat::BGR
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            spa::utils::Rectangle {
                width: DEFAULT_SIZE.0,
                height: DEFAULT_SIZE.1
            },
            spa::utils::Rectangle {
                width: 1,
                height: 1
            },
            spa::utils::Rectangle {
                width: LARGEST_SIDE,
                height: LARGEST_SIDE
            }
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            spa::utils::Fraction { num: 0, denom: 1 },
            spa::utils::Fraction { num: 0, denom: 1 },
            spa::utils::Fraction {
                num: rate,
                denom: 1
            }
        ),
    );
    serialize(object)
}

/// One format with the modifiers the GPU imports, as an `EnumFormat`. The
/// property is mandatory, so a compositor without DMA-BUF skips the offer, and
/// the choice stays open for the compositor to settle on one it can allocate.
fn dma_format_offer(
    rate_hz: f64,
    format: VideoFormat,
    modifiers: &[u64],
) -> Result<Vec<u8>, String> {
    let shm = format_offer(rate_hz)?;
    let (_, value) = spa::pod::deserialize::PodDeserializer::deserialize_any_from(&shm)
        .map_err(|_| "PipeWire: the format offer can't be read back")?;
    let Value::Object(mut object) = value else {
        return Err("PipeWire: the format offer is not an object".to_owned());
    };
    let format_key = spa::param::format::FormatProperties::VideoFormat.as_raw();
    for property in &mut object.properties {
        if property.key == format_key {
            property.value = Value::Id(spa::utils::Id(format.as_raw()));
        }
    }
    // The bits of the 64-bit modifier, carried in PipeWire's signed long.
    let longs: Vec<i64> = modifiers.iter().map(|m| m.cast_signed()).collect();
    let default = *longs
        .first()
        .ok_or("PipeWire: a format without modifiers")?;
    object.properties.push(Property {
        key: spa::param::format::FormatProperties::VideoModifier.as_raw(),
        flags: PropertyFlags::MANDATORY | PropertyFlags::DONT_FIXATE,
        value: Value::Choice(ChoiceValue::Long(Choice(
            ChoiceFlags::empty(),
            ChoiceEnum::Enum {
                default,
                alternatives: longs,
            },
        ))),
    });
    serialize(object)
}

/// DMA-BUF buffers. Their planes, sizes and strides are the modifier's.
fn dma_buffer_offer() -> Result<Vec<u8>, String> {
    serialize(Object {
        type_: spa::utils::SpaTypes::ObjectParamBuffers.as_raw(),
        id: spa::param::ParamType::Buffers.as_raw(),
        properties: vec![
            buffer_count(),
            Property {
                key: spa::sys::SPA_PARAM_BUFFERS_dataType,
                flags: PropertyFlags::empty(),
                value: Value::Int(1 << spa::sys::SPA_DATA_DmaBuf),
            },
        ],
    })
}

/// How many buffers the stream asks for.
fn buffer_count() -> Property {
    Property {
        key: spa::sys::SPA_PARAM_BUFFERS_buffers,
        flags: PropertyFlags::empty(),
        value: Value::Choice(ChoiceValue::Int(Choice(
            ChoiceFlags::empty(),
            ChoiceEnum::Range {
                default: 8,
                min: 2,
                max: 16,
            },
        ))),
    }
}

/// The buffers the agent can read: one plane of shared memory (`MemFd` or
/// `MemPtr`, not DMA-BUF), at least as large as the picture. The compositor
/// may use more than that, for stride padding.
fn buffer_offer(width: u32, height: u32, layout: PixelLayout) -> Result<Vec<u8>, String> {
    let too_big = |_| "the screen is too large for PipeWire's buffer sizes".to_owned();
    let stride = i32::try_from(width as usize * layout.bytes_per_pixel()).map_err(too_big)?;
    let size = stride
        .checked_mul(i32::try_from(height).map_err(too_big)?)
        .ok_or("the screen is too large for PipeWire's buffer sizes")?;
    let range = |least: i32| {
        Value::Choice(ChoiceValue::Int(Choice(
            ChoiceFlags::empty(),
            ChoiceEnum::Range {
                default: least,
                min: least,
                max: i32::MAX,
            },
        )))
    };
    let property = |key: u32, value: Value| Property {
        key,
        flags: PropertyFlags::empty(),
        value,
    };
    let kinds = (1 << spa::sys::SPA_DATA_MemFd) | (1 << spa::sys::SPA_DATA_MemPtr);
    let object = Object {
        type_: spa::utils::SpaTypes::ObjectParamBuffers.as_raw(),
        id: spa::param::ParamType::Buffers.as_raw(),
        properties: vec![
            buffer_count(),
            property(spa::sys::SPA_PARAM_BUFFERS_blocks, Value::Int(1)),
            property(spa::sys::SPA_PARAM_BUFFERS_size, range(size)),
            property(spa::sys::SPA_PARAM_BUFFERS_stride, range(stride)),
            property(spa::sys::SPA_PARAM_BUFFERS_dataType, Value::Int(kinds)),
        ],
    };
    serialize(object)
}

fn serialize(object: Object) -> Result<Vec<u8>, String> {
    spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &Value::Object(object),
    )
    .map(|(cursor, _)| cursor.into_inner())
    .map_err(|error| format!("PipeWire: a parameter can't be built: {error:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(pod: &[u8]) -> Object {
        let value = spa::pod::deserialize::PodDeserializer::deserialize_any_from(pod)
            .unwrap()
            .1;
        match value {
            Value::Object(object) => object,
            other => panic!("not an object: {other:?}"),
        }
    }

    #[test]
    fn the_dma_offer_names_one_format_and_leaves_the_modifier_open() {
        let offer =
            object(&dma_format_offer(30.0, VideoFormat::BGRA, &[0, u64::MAX >> 8]).unwrap());
        let property = |key: spa::param::format::FormatProperties| {
            offer
                .properties
                .iter()
                .find(|property| property.key == key.as_raw())
        };
        let format = property(spa::param::format::FormatProperties::VideoFormat).unwrap();
        assert_eq!(
            format.value,
            Value::Id(spa::utils::Id(VideoFormat::BGRA.as_raw()))
        );
        let modifier = property(spa::param::format::FormatProperties::VideoModifier).unwrap();
        assert_eq!(
            modifier.flags,
            PropertyFlags::MANDATORY | PropertyFlags::DONT_FIXATE
        );
        let shm = object(&format_offer(30.0).unwrap());
        assert_eq!(shm.properties.len() + 1, offer.properties.len());
    }
}
