// What the pairing task (#/setup/pair-hue) keeps in this browser: which bridge
// it is about, so that a reload or "Finish later" comes back to it. No secrets.
import * as wizard from "../wizard";
import type { Bridge } from "./pairing";

const DRAFT = "pair-hue-draft";
const TASK = "pair-hue";
const EMPTY = { instance: "", id: "", name: "", address: "" };

export interface PairingDraft {
  /** The bridge's instance, once it is added. */
  instance: string;
  /** A bridge found or typed before the wizard opened. */
  bridge?: Bridge;
}

export function pairingDraft(): PairingDraft {
  const { instance, id, name, address } = wizard.load(DRAFT, EMPTY);
  return address ? { instance, bridge: { id, name, address } } : { instance };
}

/** The bridge the task is about from now on; it hasn't been left half way yet. */
export function startPairing({ instance, bridge }: PairingDraft): void {
  wizard.store(DRAFT, { ...EMPTY, instance, ...bridge });
  wizard.store(TASK, wizard.START);
}

/** Its instance is there, so the section offers to continue; without one it starts over. */
export function keepPairing(instance: string): void {
  wizard.store(DRAFT, { ...EMPTY, instance });
  wizard.store(TASK, instance ? { ...wizard.START, at: "pair" } : wizard.START);
}
