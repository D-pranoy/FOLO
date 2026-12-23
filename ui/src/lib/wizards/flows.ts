// The first runs of docs/architecture/ui.md#wizards. The photosensitivity
// warning is in each of them and can't be skipped (ADR-0033 D4).

import type { Step } from "./wizard";

export type Flow = "controller" | "source" | "client";

export type StepId =
  | "welcome"
  | "warning"
  | "role"
  | "audio"
  | "lights"
  | "zone"
  | "scene"
  | "add"
  | "join"
  | "inputs"
  | "connect"
  | "done";

export interface FirstRunStep extends Step<StepId> {
  title: string;
  /** What it says while the step has no page of its own. */
  text?: string;
}

const welcome: FirstRunStep = {
  id: "welcome",
  title: "Welcome to FOLO",
  text: "A few questions set up your lights. Anything you skip can be done later.",
};
const warning: FirstRunStep = { id: "warning", title: "Flashing lights", required: true };
const done: FirstRunStep = { id: "done", title: "Ready", text: "Setup is finished." };

export const FLOWS: Record<Flow, readonly FirstRunStep[]> = {
  controller: [
    welcome,
    warning,
    { id: "role", title: "This computer's job", text: "This computer is a controller: it drives the lights." },
    { id: "audio", title: "Audio", text: "Choose what FOLO listens to in Sources." },
    { id: "lights", title: "Find lights", text: "Add Hyperion, WLED or a Hue bridge in Devices." },
    { id: "zone", title: "Create a zone", text: "Group your lights into a zone in Zones." },
    { id: "scene", title: "Pick a scene", text: "Choose how the zone looks in Scenes." },
    { id: "add", title: "Add a source", text: "Another computer can send its sound to this controller." },
    done,
  ],
  source: [
    welcome,
    warning,
    { id: "join", title: "Join a controller" },
    { id: "inputs", title: "Check inputs", text: "Choose what this computer sends in Sources." },
    done,
  ],
  client: [welcome, warning, { id: "connect", title: "Connect to a controller" }, done],
};
