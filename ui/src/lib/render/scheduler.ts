// The one frame scheduler (docs/specs/visual-design.md#performance-rules):
// nothing runs at the display's refresh rate. Stream data, input, a resize or a
// state change invalidates, and what is invalid is drawn once in the next frame.

export interface Job {
  /** Asks for this job to be drawn in the next frame. */
  invalidate(): void;
  dispose(): void;
}

export interface Scheduler {
  /** A drawing, run once in the next frame and again after each invalidation. */
  add(draw: () => void): Job;
  /** Asks for every job to be drawn in the next frame. */
  invalidate(): void;
}

export function createScheduler(
  request: (frame: () => void) => unknown = (frame) => requestAnimationFrame(frame),
): Scheduler {
  const jobs = new Set<{ draw: () => void; dirty: boolean }>();
  let requested = false;

  function schedule(): void {
    if (requested) return;
    requested = true;
    request(frame);
  }

  function frame(): void {
    requested = false;
    // Taken first: what a drawing invalidates belongs to the next frame
    const due = [...jobs].filter((job) => job.dirty);
    for (const job of due) job.dirty = false;
    for (const job of due) {
      if (!jobs.has(job)) continue;
      try {
        job.draw();
      } catch (cause) {
        console.error(cause); // one broken drawing mustn't stop the others
      }
    }
  }

  return {
    add(draw) {
      const job = { draw, dirty: true };
      jobs.add(job);
      schedule();
      return {
        invalidate() {
          if (!jobs.has(job)) return;
          job.dirty = true;
          schedule();
        },
        dispose: () => void jobs.delete(job),
      };
    },
    invalidate() {
      if (!jobs.size) return;
      for (const job of jobs) job.dirty = true;
      schedule();
    },
  };
}

/** The page's scheduler. */
export const frames = createScheduler();
