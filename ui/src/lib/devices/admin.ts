// Basic device administration (ADR-0014) over /providers/{id}/admin/{action}.
// A read answers current values; nothing changes without a POST.

import type { Client } from "../api/client";

export type Values = Record<string, unknown>;

const PATH = "/providers/{id}/admin/{action}";

export const record = (value: unknown): Values =>
  typeof value === "object" && value !== null && !Array.isArray(value) ? (value as Values) : {};
export const list = (value: unknown): Values[] => (Array.isArray(value) ? value.map(record) : []);
export const text = (value: unknown): string => (typeof value === "string" ? value : "");
export const number = (value: unknown, otherwise = 0): number =>
  typeof value === "number" && Number.isFinite(value) ? value : otherwise;

export async function readAdmin(client: Client, id: string, action: string): Promise<Values> {
  return record(await client.get(PATH, { path: { id, action } }));
}

export async function changeAdmin(client: Client, id: string, action: string, body: Values): Promise<Values> {
  return record(await client.post(PATH, { path: { id, action }, body: body as Record<string, never> }));
}

/** A change the user is asked to confirm: what it does, then what is sent. */
export interface Change {
  action: string;
  body: Values;
  summary: string;
}

/** A link to a device's own UI, only when it is a web address. */
export function webLink(value: unknown): string | null {
  const url = text(value);
  return /^https?:\/\//i.test(url) ? url : null;
}

const onOff = (on: boolean): string => (on ? "on" : "off");

export const wled = {
  power: (on: boolean): Change => ({ action: "power", body: { on }, summary: `Turn the device ${onOff(on)}.` }),
  brightness: (from: number, bri: number): Change => ({
    action: "brightness",
    body: { bri },
    summary: `Set the device's master brightness from ${from} to ${bri} (of 255).`,
  }),
  rename: (from: string, name: string): Change => ({
    action: "rename",
    body: { name },
    summary: `Rename the device from “${from}” to “${name}”.`,
  }),
  reboot: (): Change => ({
    action: "reboot",
    body: {},
    summary: "Restart the device. Its lights stop following FOLO until it is back.",
  }),
  createSegment: (start: number, stop: number, name: string): Change => ({
    action: "segments",
    body: { op: "create", start, stop, name },
    summary: `Create the segment “${name}” on LEDs ${start} to ${stop - 1} of the device.`,
  }),
  editSegment: (id: number, start: number, stop: number, name: string): Change => ({
    action: "segments",
    body: { op: "edit", id, start, stop, name },
    summary: `Change segment ${id} to “${name}” on LEDs ${start} to ${stop - 1}.`,
  }),
  deleteSegment: (id: number): Change => ({
    action: "segments",
    body: { op: "delete", id },
    summary: `Delete segment ${id} from the device. FOLO can't undo this.`,
  }),
};

export const hyperion = {
  instance: (instance: number): Change => ({
    action: "instances",
    body: { instance },
    summary: `Apply the settings below to instance ${instance}. Nothing changes on Hyperion.`,
  }),
  clear: (priority: number): Change => ({
    action: "priorities",
    body: { priority },
    summary:
      priority === -1
        ? "Clear every priority on Hyperion, FOLO's and other apps'."
        : `Clear priority ${priority} on Hyperion.`,
  }),
  component: (component: string, enabled: boolean): Change => ({
    action: "components",
    body: { component, enabled },
    summary: `Switch ${component} ${onOff(enabled)} on Hyperion.`,
  }),
  source: (priority: number | null): Change =>
    priority === null
      ? { action: "source", body: { auto: true }, summary: "Let Hyperion pick the source automatically." }
      : { action: "source", body: { priority }, summary: `Pin Hyperion to priority ${priority}.` },
  brightness: (from: number | null, brightness: number): Change => ({
    action: "brightness",
    body: { brightness },
    summary: `Set Hyperion's brightness${from === null ? "" : ` from ${from}`} to ${brightness} (of 100).`,
  }),
};
