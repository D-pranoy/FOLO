// What the screen-sync wizard and the zone's banner work out from the documents
// and the live status (docs/architecture/ui.md#wizards). Neither ever sees a
// picture of the screen: the status carries its state and its black bars only
// (ADR-0037 D9), and nothing here subscribes to a surface.

import type { components } from "../../api/schema";
import type { LiveStatus, Scene, ShowDocument, Source, Zone } from "../../api/types";
import type { Layer } from "../../logic/layers";
import type { ScreenInput } from "../../sources/sources";
import type { Step } from "../wizard";

export type ScreenStatus = components["schemas"]["ScreenStatus"];
export type Bars = components["schemas"]["ScreenBars"];
export type Preset = ScreenInput["black_bars"]["preset"];
type Surface = Zone["surfaces"][number];

export type StepId = "source" | "screen" | "zone" | "consent" | "bars" | "done";
export interface ScreenStep extends Step<StepId> {
  title: string;
}

const STEPS: readonly ScreenStep[] = [
  { id: "source", title: "Which computer?" },
  { id: "screen", title: "Which screen?" },
  { id: "zone", title: "Which zone shows it?" },
  { id: "consent", title: "Permission to capture" },
  { id: "bars", title: "Black bars" },
  // Start at sign-in goes before this one once the API can set it (RB-19)
  { id: "done", title: "Screen sync is set up" },
];

/** The source is asked for only when there is a choice. */
export const stepsFor = (sources: number): readonly ScreenStep[] =>
  sources > 1 ? STEPS : STEPS.filter((s) => s.id !== "source");

/** What was chosen, kept with the progress. */
export interface Choices {
  source: string;
  screen: string;
  zone: string;
}
export const NOTHING: Choices = { source: "", screen: "", zone: "" };

const PAGE = "#/sources/screen";

export const wizardHref = (source: string): string => `${PAGE}/${encodeURIComponent(source)}`;

/** The source the wizard's address names, empty for none; `null` for any other address. */
export function wizardSource(hash: string): string | null {
  if (hash !== PAGE && !hash.startsWith(`${PAGE}/`)) return null;
  try {
    return decodeURIComponent(hash.slice(PAGE.length + 1));
  } catch {
    return "";
  }
}

/** The saved screens with `input` on and the others off: one is captured at a time. */
export function onlyScreen(saved: readonly ScreenInput[], input: ScreenInput): ScreenInput[] {
  const others = saved.filter((s) => s.id !== input.id);
  const chosen = { ...input, enabled: true };
  if (others.length === saved.length) return [...others.map((s) => ({ ...s, enabled: false })), chosen];
  return saved.map((s) => (s.id === input.id ? chosen : { ...s, enabled: false }));
}

const isScreen = (layer: Layer): boolean => layer.effect.id === "screen" && layer.enabled;
const showsOn = (scene: Scene | undefined, role: string): boolean => !!scene?.layers_by_role[role]?.some(isScreen);

const activeScene = (show: ShowDocument, zone: Zone): Scene | undefined =>
  show.scenes.find((s) => s.id === show.active[zone.id]);

/** The surfaces the zone's scene draws a screen on. A strip shows nothing of one. */
export function screenSurfaces(zone: Zone, show: ShowDocument): Surface[] {
  const scene = activeScene(show, zone);
  return zone.surfaces.filter((s) => s.kind === "canvas" && showsOn(scene, s.role));
}

/** The surface a zone shows a screen on: one that does already, the TV's, or any canvas. */
export function surfaceFor(zone: Zone, show: ShowDocument): Surface | undefined {
  const canvases = zone.surfaces.filter((s) => s.kind === "canvas");
  return screenSurfaces(zone, show)[0] ?? canvases.find((s) => s.role === "canvas.screen") ?? canvases[0];
}

/** The zones that can show a screen, those made for one first. */
export const screenZones = (zones: readonly Zone[]): Zone[] =>
  zones
    .filter((z) => z.surfaces.some((s) => s.kind === "canvas"))
    .sort((a, b) => Number(b.type === "screen") - Number(a.type === "screen"));

/** Which lights won't follow the surface, in words; empty when all of them do. */
export function strayLights(zone: Zone, surface: Surface): string {
  const all = zone.targets.length;
  const stray = zone.targets.filter((t) => !zone.mappings.some((m) => m.surface === surface.id && m.target === t.id));
  if (!stray.length) return "";
  if (stray.length === all) {
    return `None of the lights in ${zone.name} are mapped to its screen surface yet, so they won't follow the picture.`;
  }
  const names = stray.map((t) => t.name || t.id).join(", ");
  return `Not every light in ${zone.name} is mapped to its screen surface. These won't follow the picture: ${names}.`;
}

/**
 * Whether the zone is on. The document has only its switch: a zone whose lights
 * an earlier one drives is off all the same (docs/specs/client-api.md#zone-activation).
 */
export const isOn = (zone: Zone, live: LiveStatus | null): boolean =>
  zone.active && live?.zones[zone.id]?.active !== false;

/** Whether the zone has all that capture waits for (ADR-0037 D3). */
export function showsScreen(zone: Zone, show: ShowDocument, source: { id: string }, live: LiveStatus | null): boolean {
  return isOn(zone, live) && screenSurfaces(zone, show).some((s) => s.sources[0] === source.id);
}

/**
 * The other sources whose screens the node has captured for the surface too:
 * those it names, wherever they come in its order, and those that list it, with
 * a screen on (ADR-0057 D1, D2).
 */
export const alsoCaptured = (surface: Surface, sources: readonly Source[], chosen: string): Source[] =>
  sources.filter(
    (s) =>
      s.id !== chosen &&
      (surface.sources.includes(s.id) || s.surfaces.includes(surface.id)) &&
      s.inputs.screens.some((each) => each.enabled),
  );

const SCENE = "Screen sync";

/** The scene's layers of every role but one, to compare. */
const others = (scene: Scene | undefined, role: string): string =>
  JSON.stringify(
    Object.entries(scene?.layers_by_role ?? {})
      .filter(([name, layers]) => name !== role && layers.length)
      .sort(([a], [b]) => (a < b ? -1 : 1)),
  );

/**
 * Makes the zone's scene show the screen on `role`: a copy of the one it plays,
 * whose layers of the other roles stay. The scene itself may be another zone's
 * too, so it is left alone.
 */
export function putScreen(show: ShowDocument, zone: Zone, role: string, newId: () => string): void {
  const now = activeScene(show, zone);
  if (showsOn(now, role)) return;
  // The copy an earlier run made, when it still goes with the rest of the scene
  const made = show.scenes.find((s) => s.name === SCENE && showsOn(s, role) && others(s, role) === others(now, role));
  if (made) {
    show.active[zone.id] = made.id;
    return;
  }
  const gone = new Set((now?.layers_by_role[role] ?? []).map((l) => l.id));
  const layer = {
    id: newId(),
    name: "Screen",
    effect: { id: "screen", version: "1.0.0" },
    // Left out parameters take the effect's defaults
    params: {},
    region: { kind: "rect", x: 0, y: 0, width: 1, height: 1 },
    blend: "max",
    axis: "linear_x",
    enabled: true,
    solo: false,
    lane: -1,
  } as unknown as Layer;
  const scene: Scene = {
    id: newId(),
    name: SCENE,
    tags: [],
    layers_by_role: { ...structuredClone(now?.layers_by_role ?? {}), [role]: [layer] },
    macros: structuredClone(now?.macros ?? []).map((m) => ({
      ...m,
      targets: m.targets.filter((t) => !gone.has(t.layer)),
    })),
  };
  show.scenes.push(scene);
  show.active[zone.id] = scene.id;
}

/** Where a capture is, in words. */
export interface CaptureView {
  label: string;
  status: "ok" | "warn" | "err" | "off";
  text: string;
  /** The picture arrives, or nothing here can tell. */
  ready: boolean;
  /** The privacy setting that refuses it. */
  settings?: string;
  /** It ended, and isn't tried again until it is asked for anew. */
  ended?: boolean;
}

/** The link, when it is one to Windows' settings: a status can come from another computer. */
export const settingsUri = (status: ScreenStatus | undefined): string | undefined =>
  status?.settings_uri?.startsWith("ms-settings:") ? status.settings_uri : undefined;

export function captureView(
  live: LiveStatus | null,
  source: { id: string; name: string; local: boolean },
  screen: string,
): CaptureView {
  const entry = live?.sources[source.id];
  const status = entry?.screen;
  if (!status) {
    // Only the node's own capture is reported (docs/specs/client-api.md)
    if (entry && !source.local) {
      return {
        label: "Not reported",
        status: "off",
        text: `${source.name} doesn't report its capture here. If it asks for permission, answer on that computer.`,
        ready: true,
      };
    }
    return { label: "No status", status: "off", text: "Waiting for the state of the capture…", ready: false };
  }
  const said = status.message;
  const settings = settingsUri(status);
  switch (status.state) {
    case "capturing":
      // Still the one before, until the agent has changed over
      if (status.screen !== screen) break;
      if (status.protected) {
        return {
          label: "Protected content",
          status: "warn",
          text: "The screen is captured, but protected content is on it now, and that can't be captured.",
          ready: true,
        };
      }
      return { label: "Capturing", status: "ok", text: "The screen is captured.", ready: true };
    case "waiting_consent":
      return {
        label: "Waiting for permission",
        status: "warn",
        text:
          // The page may be open on another device, so not "this computer"
          `The desktop of ${source.local ? "the computer FOLO runs on" : source.name}` +
          " is asking which screen FOLO may capture. Answer there, then go on here.",
        ready: false,
      };
    case "paused":
      if (settings) {
        return {
          label: "Not allowed",
          status: "err",
          text: "Windows' privacy setting refuses screen capture. Allow it, and capture starts within a few seconds.",
          ready: false,
          settings,
        };
      }
      return { label: "Paused", status: "warn", text: said ?? "Capture is paused.", ready: false };
    case "error":
      return {
        label: "Error",
        status: "err",
        text: said ?? "The screen can't be captured.",
        ready: false,
        ended: true,
      };
    case "unavailable":
      return { label: "Unavailable", status: "err", text: said ?? "Nothing here can capture a screen.", ready: false };
    case "off":
      return {
        label: "Off",
        status: "off",
        text: screen
          ? "Nothing is captured until a zone that is on shows the screen. Go back to choose one."
          : "No screen is switched on. Go back to choose a screen and a zone.",
        ready: false,
      };
  }
  return { label: "Starting", status: "warn", text: "Starting the capture…", ready: false };
}

/** What the wizard's end can say for sure. */
export function outcome(
  view: CaptureView,
  { source, zone, screen }: { source: string; zone: string | undefined; screen: string },
): string {
  if (!screen)
    return "No screen is switched on, so nothing is captured. Open this again to choose a screen and a zone.";
  if (!zone) return "No zone shows the screen yet, so nothing is captured. Open this again to choose one.";
  if (view.ready && view.status !== "off") return `${zone} follows the screen of ${source}.`;
  return `${zone} is set up to follow the screen of ${source}. ${view.text}`;
}

const percent = (share: number): string => `${Math.round(share * 100)}%`;

/** The bars in words: what the preview shows, for everyone. */
export function barsText(bars: Bars): string {
  const pair = (a: number, b: number, one: string, two: string): string[] => {
    if (Math.round(a * 100) === Math.round(b * 100))
      return a >= 0.005 ? [`${percent(a)} at the ${one} and ${two}`] : [];
    return [
      ...(a >= 0.005 ? [`${percent(a)} at the ${one}`] : []),
      ...(b >= 0.005 ? [`${percent(b)} at the ${two}`] : []),
    ];
  };
  const found = [...pair(bars.top, bars.bottom, "top", "bottom"), ...pair(bars.left, bars.right, "left", "right")];
  return found.length ? `Black bars: ${found.join(", ")}` : "No black bars";
}

/** The picture between the bars, as shares of the frame. */
export function picture(bars: Bars): { left: number; top: number; width: number; height: number } {
  const share = (v: number): number => Math.min(1, Math.max(0, v));
  const [left, top] = [share(bars.left), share(bars.top)];
  return { left, top, width: share(1 - left - share(bars.right)), height: share(1 - top - share(bars.bottom)) };
}

/** What a zone that shows a screen has to say about it. */
export interface Notice {
  kind: "protected" | "refused";
  source: string;
  settings?: string;
}

/** The sources whose screens the zone may be showing. */
export function screenSources(zone: Zone, show: ShowDocument): string[] {
  return [...new Set(screenSurfaces(zone, show).flatMap((s) => s.sources))];
}

export function zoneNotice(zone: Zone, show: ShowDocument, live: LiveStatus | null): Notice | undefined {
  if (!live || !isOn(zone, live)) return undefined;
  const driving = screenSurfaces(zone, show).flatMap((surface) => {
    const up = surface.sources.filter((id) => live.sources[id]?.state === "connected");
    // The first one there is drives the surface, unless they are blended
    return surface.blend_sources ? up : up.slice(0, 1);
  });
  for (const source of driving) {
    const status = live.sources[source]?.screen;
    if (!status) continue;
    const settings = settingsUri(status);
    if (settings) return { kind: "refused", source, settings };
    if (status.protected) return { kind: "protected", source };
  }
  return undefined;
}

/**
 * Whether an `ms-settings:` link opens the setting of the computer FOLO runs on:
 * the browser is on Windows, and on that very computer.
 */
export const opensSettings = (agent: string, host: string): boolean =>
  agent.includes("Windows NT") && ["localhost", "127.0.0.1", "[::1]"].includes(host);
