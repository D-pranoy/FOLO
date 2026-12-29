// The task wizards that are built. To add one: write the component, taking
// `TaskProps`, and name it here; its section, the first run and `#/setup/<id>`
// then offer it. A task left out is offered nowhere.
//
// Still to come: "add-device".

import type { Component } from "svelte";

import type { Session } from "../stores/session";
import AddSource from "./tasks/AddSource.svelte";
import AddWled from "./tasks/AddWled.svelte";
import CreateZone from "./tasks/CreateZone.svelte";
import PairHue from "./tasks/PairHue.svelte";
import SyncScreen from "./tasks/SyncScreen.svelte";
import type { TaskId } from "./tasks";

export interface TaskProps {
  session: Session;
  /** Leaves the wizard, finished or for later; `next` opens another one. */
  onclose: (next?: TaskId) => void;
}

export const BUILT: Partial<Record<TaskId, Component<TaskProps>>> = {
  "add-source": AddSource,
  "create-zone": CreateZone,
  "add-wled": AddWled,
  "pair-hue": PairHue,
  "screen-sync": SyncScreen,
};
