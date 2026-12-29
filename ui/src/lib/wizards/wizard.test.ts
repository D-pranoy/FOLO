import { afterEach, describe, expect, it, vi } from "vitest";

import {
  halfway,
  back,
  complete,
  current,
  due,
  goTo,
  load,
  owes,
  resume,
  skip,
  skipAll,
  START,
  store,
  type Step,
} from "./wizard";

const STEPS: Step[] = [{ id: "welcome" }, { id: "warning", required: true }, { id: "role" }, { id: "done" }];
const at = (p: typeof START): string => current(STEPS, p).id;

describe("a wizard", () => {
  it("goes step by step to its end", () => {
    let p = START;
    for (const id of ["welcome", "warning", "role", "done"]) {
      expect(at(p)).toBe(id);
      expect(p.closed).toBe(false);
      p = complete(STEPS, p);
    }
    expect(p.closed).toBe(true);
  });

  it("skips a step, but not a required one", () => {
    const warning = skip(STEPS, START);
    expect(at(warning)).toBe("warning");
    expect(skip(STEPS, warning)).toBe(warning);
  });

  it("shows the required step to someone who skips everything", () => {
    const warning = skipAll(STEPS, START);
    expect(at(warning)).toBe("warning");
    expect(warning.closed).toBe(false);
    expect(complete(STEPS, warning).closed).toBe(true);
  });

  it("closes at once when nothing required is left", () => {
    const p = complete(STEPS, complete(STEPS, START));
    expect(skipAll(STEPS, p).closed).toBe(true);
  });

  it("goes back, and keeps a done step done", () => {
    const role = complete(STEPS, complete(STEPS, START));
    const again = back(STEPS, role);
    expect(at(again)).toBe("warning");
    expect(at(complete(STEPS, again))).toBe("role");
    expect(skip(STEPS, back(STEPS, back(STEPS, role))).skipped).toEqual([]);
  });

  it("resumes at the first step that isn't done", () => {
    const closed = skipAll(STEPS, complete(STEPS, skip(STEPS, START)));
    expect(closed.closed).toBe(true);
    const open = resume(STEPS, closed);
    expect(at(open)).toBe("welcome");
    expect(open.closed).toBe(false);
    // The warning is already acknowledged, so it isn't asked again
    expect(at(complete(STEPS, open))).toBe("role");
  });

  it("starts a finished one over", () => {
    const finished = STEPS.reduce((p) => complete(STEPS, p), START);
    const again = resume(STEPS, finished);
    expect(again).toEqual(START);
    expect(at(complete(STEPS, again))).toBe("warning");
  });
});

describe("a required step that was never done", () => {
  const shown = (p: Partial<typeof START>): string => at(due(STEPS, { ...START, ...p }));

  it("comes before any later step and before the end, whatever was stored", () => {
    expect(shown({ at: "done", done: ["welcome", "role"] })).toBe("warning");
    expect(shown({ at: "role", skipped: ["warning"] })).toBe("warning");
    const left = due(STEPS, { ...START, closed: true });
    expect([at(left), left.closed, owes(STEPS, left)]).toEqual(["warning", false, true]);
    // Answered, it is as closed as it was
    expect(complete(STEPS, left)).toMatchObject({ closed: true });
    expect(owes(STEPS, complete(STEPS, left))).toBe(false);
  });

  it("changes nothing before it, nor once it is done", () => {
    const later = { ...START, at: "role", done: ["warning"] };
    const closed = { ...START, done: ["warning"], closed: true };
    for (const p of [START, later, closed]) expect(due(STEPS, p)).toBe(p);
  });
});

describe("a required step, looked for again", () => {
  it("is where an unanswered setup opens, however it was left", () => {
    for (const p of [START, { ...START, closed: true }, { ...START, at: "role", done: ["welcome", "role"] }]) {
      expect(at(resume(STEPS, p))).toBe("warning");
    }
  });

  it("can be gone to once it is done, and gives the place back", () => {
    // Skipped on the first visit, which still answered the warning, and opened again
    const left = complete(STEPS, skipAll(STEPS, START));
    const opened = resume(STEPS, left);
    expect(at(opened)).toBe("welcome");
    const role = complete(STEPS, opened);
    expect(at(role)).toBe("role");
    const warning = goTo(STEPS, role, "warning");
    expect(at(due(STEPS, warning))).toBe("warning");
    expect(at(complete(STEPS, warning))).toBe("role");
    expect(goTo(STEPS, role, "nothing")).toBe(role);
  });
});

describe("what is remembered", () => {
  afterEach(() => vi.unstubAllGlobals());

  const storage = (): void => {
    const values = new Map<string, string>();
    vi.stubGlobal("localStorage", {
      getItem: (key: string) => values.get(key) ?? null,
      setItem: (key: string, value: string) => void values.set(key, value),
    });
  };

  it("tells what was left half way from what was finished", () => {
    let progress = complete(STEPS, START);
    expect([START, progress].map(halfway)).toEqual([false, true]);
    while (!progress.closed) progress = complete(STEPS, progress);
    expect(halfway(progress)).toBe(false);
    expect(halfway({ ...START, at: "role", closed: true })).toBe(true);
  });

  it("is read back", () => {
    storage();
    store("one", complete(STEPS, START));
    store("two", { ...START, closed: true });
    expect(load("one", START).done).toEqual(["welcome"]);
    expect(load("two", START).closed).toBe(true);
    expect(load("three", START)).toBe(START);
  });

  it("ignores values of the wrong kind", () => {
    storage();
    store("one", { done: "welcome", closed: "yes", at: "role" });
    expect(load("one", START)).toEqual({ ...START, at: "role" });
  });

  it("starts again without storage", () => {
    store("one", START);
    expect(load("one", START)).toBe(START);
  });
});
