import { describe, expect, it } from "vitest";

import { routeOf } from "../logic/routes";
import { ADD_SOURCE, ADD_WLED, CREATE_ZONE, fits, taskHref, taskOf, TASKS, type TaskId, type TaskStep } from "./tasks";
import * as wizard from "./wizard";

describe("the task in the hash", () => {
  it("survives a reload", () => {
    for (const id of Object.keys(TASKS) as TaskId[]) expect(taskOf(taskHref(id))).toBe(id);
  });

  it("is none for anything else", () => {
    for (const hash of ["", "#/", "#/setup", "#/setup/nothing", "#/setup/toString", "#/zones/add-wled"]) {
      expect(taskOf(hash)).toBeUndefined();
    }
  });

  it("leaves the sections alone", () => {
    expect(routeOf(taskHref("add-wled"))).toBe("home");
  });
});

it("offers a source nothing, as each task needs zones or devices", () => {
  const ids = Object.keys(TASKS) as TaskId[];
  expect(ids.filter((id) => fits(id, "source"))).toEqual([]);
  expect(ids.every((id) => fits(id, "controller"))).toBe(true);
  expect(ids.some((id) => fits(id, undefined))).toBe(false);
});

const all: [string, readonly TaskStep[]][] = [
  ["add-source", ADD_SOURCE],
  ["create-zone", CREATE_ZONE],
  ["add-wled", ADD_WLED],
];

it.each(all)("%s runs to its end, and starts anew after it", (_, steps) => {
  let progress = wizard.START;
  const seen: string[] = [];
  while (!progress.closed) {
    seen.push(wizard.current(steps, progress).id);
    progress = wizard.complete(steps, progress);
  }
  expect(seen).toEqual(steps.map((s) => s.id));
});

it.each(all)("%s leaves out only what can be done later", (_, steps) => {
  // What makes the thing itself comes first, and can't be left out
  const first = steps.findIndex((s) => s.optional);
  if (first >= 0) expect(steps.slice(first).every((s) => s.optional)).toBe(true);
  expect(steps[0]?.optional).toBeFalsy();
});
