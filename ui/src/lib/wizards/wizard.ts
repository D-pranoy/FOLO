// Where a wizard is (docs/architecture/ui.md#wizards): one step at a time, each
// done or skipped, and remembered so that it can be resumed. A required step is
// shown even to someone who skips the whole wizard.

export interface Step<Id extends string = string> {
  id: Id;
  /** Can't be skipped. */
  required?: boolean;
}

export interface Progress {
  /** The step shown; empty before the first answer. */
  at: string;
  done: readonly string[];
  skipped: readonly string[];
  /** The rest was skipped: it ends once the required steps are done. */
  leaving: boolean;
  /** Not shown until it is resumed. */
  closed: boolean;
}

export const START: Progress = { at: "", done: [], skipped: [], leaving: false, closed: false };

const settled = (p: Progress, id: string): boolean => p.done.includes(id) || p.skipped.includes(id);

/** The step to show. */
export function current<S extends Step>(steps: readonly S[], p: Progress): S {
  return steps.find((s) => s.id === p.at) ?? steps.find((s) => !settled(p, s.id)) ?? (steps[0] as S);
}

/** Whether a required step was never done, however the rest was left. */
export const owes = (steps: readonly Step[], p: Progress): boolean =>
  steps.some((s) => s.required && !p.done.includes(s.id));

/**
 * The progress with nothing past a required step that isn't done: neither a
 * later step nor the end, whatever was stored.
 */
export function due(steps: readonly Step[], p: Progress): Progress {
  const owed = steps.find((s) => s.required && !p.done.includes(s.id));
  if (!owed) return p;
  if (p.closed) return { ...p, at: owed.id, leaving: true, closed: false };
  return steps.indexOf(current(steps, p)) > steps.indexOf(owed) ? { ...p, at: owed.id } : p;
}

/** Moves on from the current step: to the next open one, or to the end. */
function advance(steps: readonly Step[], p: Progress): Progress {
  const at = steps.indexOf(current(steps, p));
  const open = (s: Step): boolean => !settled(p, s.id) && (!p.leaving || !!s.required);
  // Forward first; an earlier one is left only by going back over it
  const next = steps.slice(at + 1).find(open) ?? steps.slice(0, at).find(open);
  return next ? { ...p, at: next.id } : { ...p, leaving: false, closed: true };
}

const without = (list: readonly string[], id: string): string[] => list.filter((each) => each !== id);

export function complete(steps: readonly Step[], p: Progress): Progress {
  const { id } = current(steps, p);
  return advance(steps, { ...p, at: id, done: [...without(p.done, id), id], skipped: without(p.skipped, id) });
}

export function skip(steps: readonly Step[], p: Progress): Progress {
  const step = current(steps, p);
  if (step.required) return p;
  // Going back to a done step and skipping it takes nothing back
  const skipped = p.done.includes(step.id) ? p.skipped : [...without(p.skipped, step.id), step.id];
  return advance(steps, { ...p, at: step.id, skipped });
}

/** Skips the rest, but for the required steps still open. */
export function skipAll(steps: readonly Step[], p: Progress): Progress {
  const owed = steps.find((s) => s.required && !p.done.includes(s.id));
  return owed ? { ...p, at: owed.id, leaving: true } : { ...p, leaving: false, closed: true };
}

export function back(steps: readonly Step[], p: Progress): Progress {
  const before = steps[steps.indexOf(current(steps, p)) - 1];
  return before ? { ...p, at: before.id } : p;
}

/** Goes to a step out of its turn, done or not; what comes after it goes on where it was. */
export const goTo = (steps: readonly Step[], p: Progress, id: string): Progress =>
  steps.some((s) => s.id === id) ? { ...p, at: id, closed: false } : p;

/** Whether it was left before its end, also by skipping the rest. */
export const halfway = (p: Progress): boolean => !!p.at && !(p.closed && p.done.includes(p.at));

/** Opens it again: at a required step still owed, else at the first that isn't done; a finished one starts over. */
export function resume(steps: readonly Step[], p: Progress): Progress {
  const open = (s: Step): boolean => !p.done.includes(s.id);
  const at = steps.find((s) => s.required && open(s)) ?? steps.find(open);
  if (!at) return START;
  return { ...p, at: at.id, skipped: [], leaving: false, closed: false };
}

const KEY = "folo.wizards";

function readAll(): Record<string, unknown> {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? "null");
    return saved && typeof saved === "object" ? (saved as Record<string, unknown>) : {};
  } catch {
    return {};
  }
}

/** What is stored under a name in this browser. */
export function load<T extends object>(name: string, otherwise: T): T {
  const saved = readAll()[name];
  if (!saved || typeof saved !== "object") return otherwise;
  const result = { ...otherwise } as Record<string, unknown>;
  // Only values of the expected kind, so that a damaged entry can't break it
  for (const [key, value] of Object.entries(saved)) {
    const wanted = result[key];
    if (Array.isArray(wanted) === Array.isArray(value) && typeof wanted === typeof value) result[key] = value;
  }
  return result as T;
}

export function store(name: string, value: object): void {
  try {
    localStorage.setItem(KEY, JSON.stringify({ ...readAll(), [name]: value }));
  } catch {
    // Storage is unavailable: the wizard still works, it just starts again
  }
}
