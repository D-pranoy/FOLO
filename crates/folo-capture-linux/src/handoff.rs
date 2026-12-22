//! The hand-over between the PipeWire callbacks and the scaling thread.
//!
//! A DMA-BUF is not copied: the callback waits while the scaling thread, which
//! owns the GPU context, downscales it, so the compositor can't write into a
//! buffer that is being read.
//!
//! libpipewire may run a stream's `process` callback on its own data thread
//! as well as on the loop's thread, so the callback does the least it can: it
//! copies the buffer into a slot and returns the buffer to the compositor at
//! once, instead of holding it through the downscale. The scaling thread takes
//! the newest copy. A copy that nobody took is replaced by a newer one, but
//! the newest is never dropped, so the last picture before a still screen is
//! always scaled.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::gpu::DmaImage;
use crate::scale::PixelLayout;

/// One buffer's pixels as the compositor laid them out.
pub struct RawFrame {
    pub layout: PixelLayout,
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    /// From the first row to the last pixel of the last row.
    pub bytes: Vec<u8>,
}

/// What the scaling thread does next.
pub enum Job {
    /// Scale this shared-memory copy.
    Frame(RawFrame),
    /// Draw this DMA-BUF and answer with [`Handoff::answer`].
    Import(DmaImage),
    /// The time has come to read the picture drawn from a DMA-BUF.
    Read,
}

#[derive(Default)]
struct Slot {
    newest: Option<RawFrame>,
    /// The DMA-BUF a callback is waiting on, and the answer to it.
    import: Option<DmaImage>,
    answer: Option<bool>,
    /// A buffer to fill next, so frames of one size don't allocate.
    spare: Vec<u8>,
    closed: bool,
}

#[derive(Default)]
pub struct Handoff {
    slot: Mutex<Slot>,
    arrived: Condvar,
    answered: Condvar,
    /// One DMA-BUF at a time, whichever thread the callback runs on.
    importing: Mutex<()>,
}

impl Handoff {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Copies `source` into the newest slot, replacing the one nobody took.
    pub fn put(
        &self,
        layout: PixelLayout,
        (width, height): (usize, usize),
        stride: usize,
        source: &[u8],
    ) {
        let mut slot = self.lock();
        let mut bytes = std::mem::take(&mut slot.spare);
        if let Some(replaced) = slot.newest.take() {
            // The older copy is the better spare: it has the capacity already.
            bytes = replaced.bytes;
        }
        bytes.clear();
        bytes.extend_from_slice(source);
        slot.newest = Some(RawFrame {
            layout,
            width,
            height,
            stride,
            bytes,
        });
        drop(slot);
        self.arrived.notify_one();
    }

    /// Has the scaling thread draw `image` and waits until it has finished
    /// with the buffer. `false` when the GPU didn't take it, or nobody will.
    pub fn import(&self, image: DmaImage) -> bool {
        let _one = self
            .importing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut slot = self.lock();
        if slot.closed {
            return false;
        }
        slot.import = Some(image);
        slot.answer = None;
        self.arrived.notify_one();
        loop {
            if let Some(answer) = slot.answer.take() {
                return answer;
            }
            if slot.closed {
                return false;
            }
            slot = self
                .answered
                .wait(slot)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Releases the callback waiting in [`Handoff::import`].
    pub fn answer(&self, drawn: bool) {
        self.lock().answer = Some(drawn);
        self.answered.notify_all();
    }

    /// Waits for the next job; frames and reads not before `not_before`.
    /// `drawn` says a picture is waiting to be read. `None` once closed.
    pub fn next(&self, not_before: Instant, drawn: bool) -> Option<Job> {
        let mut slot = self.lock();
        loop {
            if slot.closed {
                return None;
            }
            let now = Instant::now();
            // The read comes first, so a stream of imports can't starve it.
            if drawn && now >= not_before {
                return Some(Job::Read);
            }
            if let Some(image) = slot.import.take() {
                return Some(Job::Import(image));
            }
            if now >= not_before
                && let Some(frame) = slot.newest.take()
            {
                return Some(Job::Frame(frame));
            }
            let wait = if slot.newest.is_some() || drawn {
                not_before.saturating_duration_since(now)
            } else {
                Duration::from_secs(1)
            };
            slot = self
                .arrived
                .wait_timeout(slot, wait)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Gives a scaled frame's memory back for the next copy.
    pub fn recycle(&self, frame: RawFrame) {
        let mut slot = self.lock();
        if slot.spare.capacity() < frame.bytes.capacity() {
            slot.spare = frame.bytes;
        }
    }

    pub fn close(&self) {
        self.lock().closed = true;
        self.arrived.notify_all();
        self.answered.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;

    use super::*;

    fn take(handoff: &Handoff, not_before: Instant) -> Option<RawFrame> {
        handoff.next(not_before, false).map(|job| match job {
            Job::Frame(frame) => frame,
            Job::Import(_) | Job::Read => panic!("not a frame"),
        })
    }

    fn image() -> DmaImage {
        DmaImage {
            fourcc: 1,
            modifier: 0,
            width: 1,
            height: 1,
            planes: Vec::new(),
        }
    }

    fn put_marked(handoff: &Handoff, mark: u8) {
        handoff.put(PixelLayout::Bgrx, (1, 1), 4, &[mark; 4]);
    }

    #[test]
    fn the_newest_frame_replaces_one_nobody_took() {
        let handoff = Handoff::default();
        put_marked(&handoff, 1);
        put_marked(&handoff, 2);
        let frame = take(&handoff, Instant::now()).unwrap();
        assert_eq!(frame.bytes, [2; 4]);
        handoff.close();
        assert!(take(&handoff, Instant::now()).is_none());
    }

    #[test]
    fn a_frame_is_held_until_its_time_and_never_dropped() {
        let handoff = Handoff::default();
        put_marked(&handoff, 9);
        let started = Instant::now();
        let held = take(&handoff, started + Duration::from_millis(120)).unwrap();
        assert_eq!(held.bytes, [9; 4]);
        assert!(started.elapsed() >= Duration::from_millis(100));
    }

    #[test]
    fn a_waiting_taker_wakes_for_a_frame_and_for_the_close() {
        let handoff = Arc::new(Handoff::default());
        let taker = {
            let handoff = Arc::clone(&handoff);
            thread::spawn(move || {
                let first = take(&handoff, Instant::now()).map(|f| f.bytes);
                let second = take(&handoff, Instant::now()).map(|f| f.bytes);
                (first, second)
            })
        };
        thread::sleep(Duration::from_millis(50));
        put_marked(&handoff, 7);
        thread::sleep(Duration::from_millis(50));
        handoff.close();
        let (first, second) = taker.join().unwrap();
        assert_eq!(first, Some(vec![7; 4]));
        assert_eq!(second, None);
    }

    #[test]
    fn an_import_waits_for_its_answer_and_is_not_held_back_by_the_rate() {
        let handoff = Arc::new(Handoff::default());
        let callback = {
            let handoff = Arc::clone(&handoff);
            thread::spawn(move || (handoff.import(image()), handoff.import(image())))
        };
        let later = Instant::now() + Duration::from_secs(60);
        assert!(matches!(handoff.next(later, true), Some(Job::Import(_))));
        thread::sleep(Duration::from_millis(50));
        assert!(!callback.is_finished());
        handoff.answer(true);
        // The second import is released by the close.
        assert!(matches!(handoff.next(later, true), Some(Job::Import(_))));
        handoff.close();
        assert_eq!(callback.join().unwrap(), (true, false));
    }

    #[test]
    fn a_drawn_picture_is_read_when_its_time_comes() {
        let handoff = Handoff::default();
        let started = Instant::now();
        let job = handoff.next(started + Duration::from_millis(120), true);
        assert!(matches!(job, Some(Job::Read)));
        assert!(started.elapsed() >= Duration::from_millis(100));
    }

    #[test]
    fn memory_comes_back_for_the_next_copy() {
        let handoff = Handoff::default();
        put_marked(&handoff, 1);
        let frame = take(&handoff, Instant::now()).unwrap();
        let capacity = frame.bytes.capacity();
        handoff.recycle(frame);
        put_marked(&handoff, 2);
        let next = take(&handoff, Instant::now()).unwrap();
        assert_eq!(next.bytes, [2; 4]);
        assert_eq!(next.bytes.capacity(), capacity);
    }
}
