<!--
  The screen-sync wizard (docs/architecture/ui.md#wizards): the screen, the zone
  that shows it, the operating system's permission and the black bars. Where it
  was left is remembered, and opening it again goes on from there.
-->
<script lang="ts">
  import type { Zone } from "../../api/types";
  import Choice from "../../components/Choice.svelte";
  import Pill from "../../components/Pill.svelte";
  import ConfirmChange from "../../devices/ConfirmChange.svelte";
  import {
    listed,
    LOCAL,
    screenRows,
    sourceName,
    withScreen,
    type Screen,
    type ScreenInput,
  } from "../../sources/sources";
  import type { Session } from "../../stores/session";
  import { writeSource, type Source } from "../../stores/source";
  import { undoToast } from "../../stores/toasts";
  import { watchSource } from "../../stores/topics";
  import { activate } from "../../zones/draft";
  import Wizard from "../Wizard.svelte";
  import * as wizard from "../wizard";
  import BarsPreview from "./BarsPreview.svelte";
  import PrivacySetting from "./PrivacySetting.svelte";
  import {
    captureView,
    isMapped,
    NOTHING,
    onlyScreen,
    putScreen,
    screenZones,
    showsScreen,
    stepsFor,
    surfaceFor,
    type Choices,
    type Preset,
  } from "./screen";

  interface Props {
    session: Session;
    /** The source it was opened from; empty for the one it was left at. */
    source?: string;
    /** Finished, or left for later. */
    onclose: () => void;
  }

  let { session, source: given = "", onclose }: Props = $props();

  // svelte-ignore state_referenced_locally
  const { live, show, zones, sources: saved } = session;

  const PRESETS = [
    ["auto", "Detect", "Finds the bars in the picture"],
    ["off", "Off", "Uses the whole screen"],
    ["21:9", "21:9", "Always leaves out the bars of a wide film"],
    ["4:3", "4:3", "Always leaves out the bars of an old show"],
  ] as const satisfies readonly (readonly [Preset, string, string])[];

  // The node's own engine by id, for while the document doesn't list it
  let local = $state.raw<Source | undefined>(undefined);
  let asked = $state(false);
  $effect(() => {
    void session.client
      .get("/sources/{id}", { path: { id: LOCAL } })
      .then((own) => (local = own))
      // A controller that runs no engine of its own
      .catch(() => undefined)
      .finally(() => (asked = true));
  });

  const sources = $derived(listed($saved.doc?.sources ?? [], local));
  const steps = $derived(stepsFor(sources.length));

  // svelte-ignore state_referenced_locally
  const start = begin(given);
  let progress = $state.raw(start.progress);
  let choices = $state.raw(start.choices);

  function begin(from: string): { progress: wizard.Progress; choices: Choices } {
    const kept = wizard.load("screen-choices", NOTHING);
    // Another source is another setup
    if (from && kept.source && from !== kept.source) {
      return { progress: wizard.START, choices: { ...NOTHING, source: from } };
    }
    const at = wizard.load("screen", wizard.START);
    // Which steps there are isn't known yet; a finished setup starts over
    const over = at.closed && at.done.includes("done");
    return {
      progress: over ? wizard.START : at.closed ? wizard.resume(stepsFor(2), at) : at,
      choices: { ...kept, source: from || kept.source },
    };
  }

  const step = $derived(wizard.current(steps, progress));
  const position = $derived(steps.indexOf(step));

  const source = $derived(sources.find((s) => s.id === choices.source) ?? sources[0]);
  const id = $derived(source?.id ?? "");
  const name = $derived(sourceName(sources, id));

  function choose(change: Partial<Choices>): void {
    choices = { ...choices, ...change };
    wizard.store("screen-choices", choices);
  }

  function move(change: (s: typeof steps, p: wizard.Progress) => wizard.Progress): void {
    progress = change(steps, progress);
    wizard.store("screen", progress);
    problem = "";
    conflicts = [];
    if (progress.closed) onclose();
  }
  const forward = (): void => move(wizard.complete);

  let problem = $state("");
  let busy = $state(false);

  async function attempt(action: () => Promise<void>): Promise<void> {
    busy = true;
    problem = "";
    try {
      await action();
    } catch (cause) {
      problem = cause instanceof Error ? cause.message : String(cause);
    } finally {
      busy = false;
    }
  }

  async function saveAll(): Promise<void> {
    for (const document of [saved, zones, show]) {
      if (!(await document.flush())) throw new Error("It couldn't be saved. Try again.");
    }
  }

  // The screens
  let found = $state.raw<{ source: string; screens: readonly Screen[] } | null>(null);
  let failed = $state(false);

  async function look(at: string): Promise<void> {
    failed = false;
    found = null;
    try {
      const { screens } = await session.client.get("/sources/{id}/inputs", { path: { id: at } });
      if (at === id) found = { source: at, screens };
    } catch {
      if (at === id) failed = true;
    }
  }
  $effect(() => {
    if (id) void look(id);
  });

  const screens = $derived(found?.source === id ? found.screens : null);
  const rows = $derived(screenRows(source?.inputs.screens ?? [], screens).filter((row) => row.present));
  const row = $derived(
    rows.find((r) => r.input.id === choices.screen) ??
      rows.find((r) => r.input.enabled) ??
      rows.find((r) => screens?.find((s) => s.id === r.input.id)?.primary) ??
      rows[0],
  );
  // What was saved, also while the list is being read
  const input = $derived(source?.inputs.screens.find((s) => s.enabled));

  function useScreen(): void {
    if (!source || !row) return;
    const chosen = row.input;
    void attempt(async () => {
      choose({ source: source.id, screen: chosen.id });
      writeSource(session, source, (s) => (s.inputs.screens = onlyScreen(s.inputs.screens, chosen)));
      await saveAll();
      forward();
    });
  }

  // The zone
  const candidates = $derived(screenZones($zones.doc?.zones ?? []));
  const zone = $derived(
    candidates.find((z) => z.id === choices.zone) ??
      candidates.find((z) => source && $show.doc && showsScreen(z, $show.doc, source)) ??
      candidates[0],
  );
  const surface = $derived(zone && $show.doc ? surfaceFor(zone, $show.doc) : undefined);
  const shows = $derived(!!zone && !!source && !!$show.doc && showsScreen(zone, $show.doc, source));
  let conflicts = $state.raw<string[]>([]);
  const nameOf = (zoneId: string): string => $zones.doc?.zones.find((z) => z.id === zoneId)?.name ?? zoneId;

  const newId = (): string =>
    Array.from(crypto.getRandomValues(new Uint8Array(4)), (b) => b.toString(16).padStart(2, "0")).join("");

  /** Gives the zone's surface to the source, and its scene the Screen effect. */
  function give(to: Zone): void {
    if (!source || !surface) return;
    const [zoneId, surfaceId, role, sourceId] = [to.id, surface.id, surface.role, source.id];
    const order = [...surface.sources];
    const scene = $show.doc?.active[zoneId];
    writeSource(session, source, (s) => {
      if (!s.surfaces.includes(surfaceId)) s.surfaces.push(surfaceId);
    });
    const drivenBy = (list: string[]): void =>
      zones.edit(zoneId, (doc) => {
        const at = doc.zones.find((z) => z.id === zoneId)?.surfaces.find((s) => s.id === surfaceId);
        if (at) at.sources = list;
      });
    if (order[0] !== sourceId) drivenBy([sourceId, ...order.filter((each) => each !== sourceId)]);
    show.edit(zoneId, (doc) => putScreen(doc, to, role, newId));
    undoToast(`${to.name} shows the screen`, () => {
      show.edit(zoneId, (doc) => {
        if (scene) doc.active[zoneId] = scene;
        else doc.active = Object.fromEntries(Object.entries(doc.active).filter(([each]) => each !== zoneId));
      });
      if (order[0] !== sourceId) drivenBy(order);
    });
  }

  function showHere(takeOver: boolean): void {
    if (!zone) return;
    const to = zone;
    void attempt(async () => {
      choose({ zone: to.id });
      conflicts = [];
      if (!to.active) {
        // First, as it may be refused: the scene is changed only for a zone that is on
        conflicts = await session.run((client) => activate(client, to.id, takeOver));
        if (conflicts.length) return;
      }
      if (!shows) {
        give(to);
        await saveAll();
      }
      forward();
    });
  }

  // The capture
  $effect(() => (id ? watchSource(session, id, ["input"]) : undefined));
  const view = $derived(captureView($live.status, { id, name, local: id === LOCAL }, input?.id ?? choices.screen));
  const bars = $derived.by(() => {
    const status = $live.status?.sources[id]?.screen;
    return status?.state === "capturing" && status.screen === input?.id ? status.bars : undefined;
  });

  function preset(value: Preset): void {
    if (!source || !input) return;
    const next: ScreenInput = { ...input, black_bars: { ...input.black_bars, preset: value } };
    writeSource(session, source, (s) => (s.inputs.screens = withScreen(s.inputs.screens, next)));
  }

  const primary = $derived.by(() => {
    const disabled = busy;
    switch (step.id) {
      case "source":
        return {
          label: "Continue",
          onclick: () => {
            choose(id === choices.source ? {} : { ...NOTHING, source: id });
            forward();
          },
        };
      case "screen":
        return { label: "Use this screen", onclick: useScreen, disabled: disabled || !row };
      case "zone":
        if (!zone) return undefined;
        return {
          label: shows ? "Continue" : zone.active ? "Show the screen here" : "Turn it on and show the screen",
          onclick: () => showHere(false),
          disabled: disabled || conflicts.length > 0,
        };
      case "consent":
        return { label: "Continue", onclick: forward, disabled: !view.ready };
      case "bars":
        return { label: "Continue", onclick: forward };
      default:
        return { label: "Finish", onclick: forward };
    }
  });
</script>

{#if asked && source}
  <Wizard
    title={step.title}
    step={position + 1}
    steps={steps.length}
    {...primary ? { primary } : {}}
    {...position > 0 ? { onback: () => move(wizard.back) } : {}}
    {...step.id !== "done" ? { onskip: () => move(wizard.skip), onskipall: () => move(wizard.skipAll) } : {}}
  >
    {#if step.id === "source"}
      <p>The computer whose screen the lights follow.</p>
      <Choice
        label="Computer"
        options={sources.map((s) => [s.id, sourceName(sources, s.id)] as const)}
        value={id}
        onchange={(value) => choose({ ...NOTHING, source: value })}
      />
    {:else if step.id === "screen"}
      {#if rows.length && row}
        <p>FOLO captures one screen of {name}, and only while a zone shows it.</p>
        <Choice
          label="Screen"
          options={rows.map((r) => [r.input.id, r.name] as const)}
          value={row.input.id}
          onchange={(value) => choose({ screen: value })}
        />
      {:else}
        <p role="status">
          {failed
            ? "Couldn't list the screens."
            : screens
              ? `No screen to capture on ${name}.`
              : "Looking for screens…"}
        </p>
        {#if failed || screens}
          <button type="button" class="btn again" onclick={() => void look(id)}>Look again</button>
        {/if}
      {/if}
    {:else if step.id === "zone"}
      {#if zone && surface}
        <p>Nothing is captured until a zone that is on shows the screen.</p>
        <Choice
          label="Zone"
          options={candidates.map((z) => [z.id, z.name] as const)}
          value={zone.id}
          onchange={(value) => {
            conflicts = [];
            choose({ zone: value });
          }}
        />
        {#if shows}
          <p class="note">{zone.name} shows it already.</p>
        {:else}
          <p class="note">
            Its lights on this surface follow the screen in place of what they do now. The scene it plays is copied, not
            changed.
          </p>
        {/if}
        {#if !isMapped(zone, surface)}
          <p class="warning">
            None of the lights in {zone.name} are mapped to its screen surface yet, so they won't follow the picture.
          </p>
        {/if}
        {#if conflicts.length}
          <ConfirmChange
            summary={`${conflicts.map(nameOf).join(", ")} drives some of these lights. Turning this zone on turns ${conflicts.length === 1 ? "it" : "them"} off.`}
            confirm="Take over"
            {busy}
            onconfirm={() => showHere(true)}
            oncancel={() => (conflicts = [])}
          />
        {/if}
      {:else}
        <p>No zone can show a screen yet. Set up a zone for the TV or screen first, then come back here.</p>
        <a class="btn again" href="#/zones">Set up a zone</a>
      {/if}
    {:else if step.id === "consent"}
      <div class="state" role="status">
        <Pill label={view.label} status={view.status} />
        <p>{view.text}</p>
      </div>
      {#if view.settings}
        <PrivacySetting uri={view.settings} source={id === LOCAL ? "" : name} />
      {/if}
    {:else if step.id === "bars"}
      <p>Films often have black bars. Leaving them out keeps the lights on the picture.</p>
      {#if input}
        <Choice label="Black bars" options={PRESETS} value={input.black_bars.preset} onchange={preset} />
      {/if}
      {#if bars && surface}
        <BarsPreview {bars} resolution={surface.resolution} />
      {:else}
        <p class="note" role="status">The bars are shown here while the screen is captured. {view.text}</p>
      {/if}
    {:else}
      <p>
        {zone && shows
          ? `${zone.name} follows the screen of ${name}.`
          : "No zone shows the screen yet, so nothing is captured. Open this again to choose one."}
      </p>
      <p class="note">The screen's settings are in Sources, and the zone's scene is in Scenes.</p>
    {/if}
    {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  </Wizard>
{:else if asked}
  <p>There is no source to capture a screen with.</p>
{/if}

<style>
  .state {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
  }

  .again {
    align-self: flex-start;
    text-decoration: none;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warning {
    color: var(--warn);
  }

  .problem {
    color: var(--err-text);
  }
</style>
