// The one "Listen to" list of the audio input: outputs, inputs and apps
// (parity checklist §12).
import type { components } from "../api/schema";

export type AudioSettings = components["schemas"]["AudioInputSettings"];
export type InputList = components["schemas"]["InputList"];

export interface Group {
  label: string;
  options: [value: string, text: string][];
}

export function sourceValue(audio: AudioSettings): string {
  if (audio.app) return `${audio.app_mode}:${audio.app}`;
  return audio.device.startsWith("in:") ? audio.device : `out:${audio.device}`;
}

export function withSource(audio: AudioSettings, value: string): AudioSettings {
  const cut = value.indexOf(":");
  const kind = value.slice(0, cut);
  const rest = value.slice(cut + 1);
  if (kind === "only" || kind === "except") return { ...audio, app: rest, app_mode: kind };
  return { ...audio, app: "", device: kind === "in" ? value : rest };
}

/** The choices, with the saved one kept while its app or device is away. */
export function sourceGroups(list: InputList | null, audio: AudioSettings): Group[] {
  const apps = list?.apps ?? [];
  const output = list?.default_output ? `Default output · ${list.default_output}` : "Default output";
  const groups: Group[] = [
    {
      label: "Everything you hear",
      options: [
        ["out:default", output],
        ...(list?.outputs ?? []).map((d): [string, string] => [`out:${d.name}`, d.name]),
      ],
    },
    { label: "Only one app", options: apps.map((a) => [`only:${a.exe}`, `${a.name}${a.active ? " · playing" : ""}`]) },
    {
      label: "Everything except one app",
      options: apps.map((a) => [`except:${a.exe}`, `Everything except ${a.name}`]),
    },
    { label: "Inputs", options: (list?.inputs ?? []).map((d) => [`in:${d.name}`, d.name]) },
  ];
  const current = sourceValue(audio);
  const listed = groups.some((g) => g.options.some(([value]) => value === current));
  if (!listed) {
    const app = audio.app.replace(/\.exe$/i, "");
    const text = audio.app
      ? `${audio.app_mode === "except" ? "Everything except " : ""}${app} · not running`
      : `${current.replace(/^(out|in):/, "")} · not connected`;
    groups.unshift({ label: "Saved", options: [[current, text]] });
  }
  // A device is saved by its name, so two of one name are one choice
  return groups.map((g) => ({ ...g, options: [...new Map(g.options)] })).filter((g) => g.options.length);
}
