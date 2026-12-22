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
    // One line for a GPU that refuses, not one a frame.
    let mut reported = false;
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
                let size = draw(&sink, gpu.as_mut(), &image)
                    .map_err(|why| {
                        if !std::mem::replace(&mut reported, true) {
                            (sink.shared.log)(
                                true,
                                &format!(
                                    "the GPU refused a DMA-BUF, asking for shared memory: {why}"
                                ),
                            );
                        }
                    })
                    .ok();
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
}

/// Closes the hand-over when the scaling thread ends, by a panic too, so no
/// callback waits for a thread that has gone.
pub struct CloseOnDrop<'a> {
    handoff: &'a Handoff,
    events: &'a UnboundedSender<StreamEvent>,
}

impl<'a> CloseOnDrop<'a> {
    pub fn new(handoff: &'a Handoff, events: &'a UnboundedSender<StreamEvent>) -> Self {
        Self { handoff, events }
    }
}

impl Drop for CloseOnDrop<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = self
                .events
                .send(StreamEvent::Ended("the scaling thread failed".to_owned()));
        }
        self.handoff.close();
    }
}

/// Draws a DMA-BUF, giving the picture's size. An error sends the stream back
/// to shared memory.
fn draw(
    sink: &FrameSink,
    gpu: Option<&mut GpuDownscaler>,
    image: &DmaImage,
) -> Result<(u16, u16), String> {
    let size = sink.output_size(image.width, image.height);
    let gpu = gpu.ok_or("there is no GPU context")?;
    gpu.draw_dmabuf(image, (size.0.into(), size.1.into()))?;
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_in_the_scaling_thread_releases_the_callback_and_ends_the_stream() {
        let handoff = Handoff::default();
        let (events, mut received) = tokio::sync::mpsc::unbounded_channel();
        std::thread::scope(|scope| {
            let scaling = scope.spawn(|| {
                let _close = CloseOnDrop::new(&handoff, &events);
                let _job = handoff.next(Instant::now(), false);
                panic!("a test panic");
            });
            let drawn = handoff.import(DmaImage {
                fourcc: 1,
                modifier: 0,
                width: 1,
                height: 1,
                planes: Vec::new(),
            });
            assert!(!drawn);
            assert!(scaling.join().is_err());
        });
        assert!(matches!(received.try_recv(), Ok(StreamEvent::Ended(_))));
    }
}
