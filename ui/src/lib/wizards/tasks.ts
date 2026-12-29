// The task wizards (docs/architecture/ui.md#wizards): their names, where each
// belongs, and their steps. registry.ts says which of them are built.

import type { Route } from "../logic/routes";
import type { Step } from "./wizard";

export type TaskId = "add-source" | "create-zone" | "add-wled" | "pair-hue" | "screen-sync" | "add-device";

export interface Task {
  name: string;
  /** The section that offers it, and where it goes back to. */
  section: Route;
  /** A source can do it too; the others need a controller. */
  onSource?: boolean;
  /** Where its progress is stored, when that isn't its id. */
  kept?: string;
}

export const TASKS: Record<TaskId, Task> = {
  "add-source": { name: "Add a source", section: "sources" },
  "screen-sync": { name: "Set up screen sync", section: "sources", kept: "screen" },
  "create-zone": { name: "Create a zone", section: "zones" },
  "add-wled": { name: "Add WLED", section: "devices" },
  "pair-hue": { name: "Pair a Hue bridge", section: "devices" },
  "add-device": { name: "Add a phone or tablet", section: "system" },
};

/** Whether a node of this role can do the task. */
export const fits = (task: TaskId, role: string | undefined): boolean =>
  role === "controller" || (role === "source" && !!TASKS[task].onSource);

/** The task is in the hash, so a reload resumes it. */
export const taskHref = (task: TaskId): string => `#/setup/${task}`;

export function taskOf(hash: string): TaskId | undefined {
  const [first, id] = hash.replace(/^#\/?/, "").split("/");
  return first === "setup" && id && Object.hasOwn(TASKS, id) ? (id as TaskId) : undefined;
}

export interface TaskStep<Id extends string = string> extends Step<Id> {
  title: string;
  /** What came before is saved, so there is no way back to it here. */
  fixed?: boolean;
  /** It can be left out, and done later elsewhere. */
  optional?: boolean;
}

export const ADD_WLED = [
  { id: "find", title: "Find the WLED light" },
  { id: "check", title: "Check the connection" },
  { id: "zone", title: "Use it in a zone" },
] as const satisfies readonly TaskStep[];

export const CREATE_ZONE = [
  { id: "type", title: "What is this zone for?" },
  { id: "name", title: "Name the zone" },
  { id: "lights", title: "Which lights are in it?" },
  { id: "place", title: "Where are the lights?", fixed: true, optional: true },
  { id: "test", title: "Test it on the lights", optional: true },
  { id: "on", title: "Turn the zone on", optional: true },
  { id: "scene", title: "Pick a scene", optional: true },
] as const satisfies readonly TaskStep[];

export const ADD_SOURCE = [
  { id: "how", title: "How should it join?" },
  { id: "join", title: "Let it join" },
  { id: "name", title: "Name the source", fixed: true, optional: true },
  { id: "zones", title: "What does it drive?", optional: true },
] as const satisfies readonly TaskStep[];

export type StepOf<Steps extends readonly TaskStep[]> = Steps[number]["id"];
