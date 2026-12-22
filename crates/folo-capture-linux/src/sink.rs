//! The scaling thread: turns the newest buffer into the picture the reader
//! takes (ADR-0037 D17), at most as often as the node asked for. A
//! shared-memory copy is scaled on the CPU; a DMA-BUF is drawn on the GPU as it
//! arrives and read back when its time comes.

use std::sync::Arc;
use std::time::{Duration, Instant};

use folo_capture_core::error::CaptureError;
use folo_capture_core::sizing::fit_in_box;
use folo_capture_core::types::{Bars, FrameFlags, Picture};
use tokio::sync::mpsc::UnboundedSender;

use crate::gpu::{DmaImage, GpuDownscaler};
use crate::handoff::{Handoff, Job};
use crate::scale::{Downscaler, SourceImage};
use crate::shared::Shared;
use crate::stream::StreamEvent;

/// The one screen's position in the agent's listing.
const SCREEN_INDEX: u16 = 0;

/// Turns the buffers of a stream into pictures for the reader.
pub struct FrameSink {
    shared: Arc<Shared>,
    downscaler: Option<Downscaler>,
}

impl FrameSink {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            downscaler: None,
        }
    }

    /// Downscales one buffer to the size that fits the box the node asked
    /// for and publishes it.
    ///
    /// # Errors
    ///
    /// [`CaptureError::Failed`] for a buffer that doesn't match its size.
    pub fn deliver(&mut self, image: &SourceImage<'_>) -> Result<(), CaptureError> {
        let input = (image.width, image.height);
        let (width, height) = self.output_size(
            u32::try_from(image.width).unwrap_or(u32::MAX),
            u32::try_from(image.height).unwrap_or(u32::MAX),
        );
        let output = (usize::from(width), usize::from(height));
        let downscaler = match self.downscaler.take() {
            Some(downscaler) if downscaler.is_for(input, output) => downscaler,
            _ => Downscaler::new(input.0, input.1, output.0, output.1)?,
        };
        let downscaler = self.downscaler.insert(downscaler);
        let pixels = downscaler.scale(image)?;
        self.publish((width, height), pixels);
        Ok(())
    }

    /// The size of the picture of a screen of `width × height`.
    fn output_size(&self, width: u32, height: u32) -> (u16, u16) {
        let target = self.shared.target();
        fit_in_box(width, height, target.box_width, target.box_height)
    }

    fn publish(&self, (width, height): (u16, u16), pixels: Vec<u8>) {
        self.shared.publish(Picture {
            screen_index: SCREEN_INDEX,
            width,
            height,
            flags: FrameFlags::default(),
            bars: Bars::default(),
            pixels,
        });
    }

    fn interval(&self) -> Duration {
        Duration::from_secs_f64(1.0 / self.shared.target().rate_hz.clamp(1.0, 60.0))
    }
}

/// The scaling thread's body: scales the newest shared-memory frame, and
/// draws each DMA-BUF at once, publishing no more often than the rate asks,
/// until the hand-over is closed.
pub fn run(
    handoff: &Handoff,
    mut sink: FrameSink,
    mut gpu: Option<GpuDownscaler>,
    events: &UnboundedSender<StreamEvent>,
) {
    let mut not_before = Instant::now();
    // The size of a picture drawn on the GPU and not read yet.
    let mut drawn = None;
    while let Some(job) = handoff.next(not_before, drawn.is_some()) {
        let started = Instant::now();
        let published = match job {
            Job::Frame(frame) => {
                let image = SourceImage {
                    layout: frame.layout,
                    width: frame.width,
                    height: frame.height,
                    stride: frame.stride,
                    data: &frame.bytes,
                };
                if let Err(error) = sink.deliver(&image) {
                    let _ = events.send(StreamEvent::Ended(error.to_string()));
                    break;
                }
                handoff.recycle(frame);
                drawn = None;
                true
            }
            Job::Import(image) => {
                let size = draw(&sink, gpu.as_mut(), &image);
                handoff.answer(size.is_some());
                drawn = size;
                false
            }
            Job::Read => match (drawn.take(), gpu.as_mut()) {
                (Some(size), Some(gpu)) => match gpu.read() {
                    Ok(pixels) => {
                        sink.publish(size, pixels);
                        true
                    }
                    Err(error) => {
                        let _ = events.send(StreamEvent::Ended(error));
                        break;
                    }
                },
                _ => false,
            },
        };
        if published {
            not_before = started + sink.interval();
        }
    }
    // A callback must not wait for a thread that has gone.
    handoff.close();
}

/// Draws a DMA-BUF, giving the picture's size, or `None` when the GPU doesn't
/// take the buffer (the stream then goes back to shared memory).
fn draw(sink: &FrameSink, gpu: Option<&mut GpuDownscaler>, image: &DmaImage) -> Option<(u16, u16)> {
    let size = sink.output_size(image.width, image.height);
    gpu?.draw_dmabuf(image, (size.0.into(), size.1.into()))
        .ok()
        .map(|()| size)
}
