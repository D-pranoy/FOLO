<!--
  The screen-sync wizard (docs/architecture/ui.md#wizards): the screen, the zone
  that shows it, the operating system's permission and the black bars. Where it
  was left is remembered, and opening it again goes on from there.
-->
<script lang="ts">
  import { ApiError } from "../../api/client";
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
  import { toast, undoToast } from "../../stores/toasts";
  import { watchSource } from "../../stores/topics";
  import { activate } from "../../zones/draft";
  import Wizard from "../Wizard.svelte";
  import * as wizard from "../wizard";
  import { captureAgain } from "./again";
  import BarsPreview from "./BarsPreview.svelte";
  import PrivacySetting from "./PrivacySetting.svelte";
  import {
    captureView,
    isOn,
    NOTHING,
    onlyScreen,
    outcome,
    putScreen,
    screenZones,
    showsScreen,
    stepsFor,
    strayLights,
    surfaceFor,
    wizardHref,
    type Choices,
    type Preset,
  } from "./screen";
  import {
    activation,
    arrangement,
    canonical,
    changed,
    noteScreens,
    takeBack,
    type Arrangement,
    type Change,
  } from "./undo";
  import { inTurn } from "./turns";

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
  let unread = $state(false);

  function readLocal(): void {
    asked = unread = false;
    void session.client
      .get("/sources/{id}", { path: { id: LOCAL } })
      .then((own) => (local = own))
      // A controller that runs no engine of its own answers 404
      .catch((cause: unknown) => (unread = !(cause instanceof ApiError && cause.status === 404)))
      .finally(() => (asked = true));
  }
  $effect(readLocal);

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
    // A finished setup starts over, and its screen is no longer the choice
    if (at.closed && at.done.includes("done")) {
      return { progress: wizard.START, choices: { ...NOTHING, source: from || kept.source } };
    }
    return {
      // Which steps there are isn't known yet
      progress: at.closed ? wizard.resume(stepsFor(2), at) : at,
      choices: { ...kept, source: from || kept.source },
    };
  }

  const step = $derived(wizard.current(steps, progress));
  const position = $derived(steps.indexOf(step));

  // The one chosen may be unpaired since; another isn't set up in its place
  const source = $derived(choices.source ? sources.find((s) => s.id === choices.source) : sources[0]);
  const id = $derived(source?.id ?? "");
  const name = $derived(sourceName(sources, id));

  function choose(change: Partial<Choices>): void {
    choices = { ...choices, ...change };
    wizard.store("screen-choices", choices);
  }

  function chooseSource(value: string): void {
    if (value !== choices.source) choose({ ...NOTHING, source: value });
    // So that a reload comes back to this one
    history.replaceState(history.state, "", wizardHref(value));
  }

  function move(change: (s: typeof steps, p: wizard.Progress) => wizard.Progress): void {
    progress = change(steps, progress);
    wizard.store("screen", progress);
    problem = "";
    conflicts = [];
    offerUndo();
    if (progress.closed) onclose();
  }
  const forward = (): void => move(wizard.complete);

  function skip(): void {
    // Undecided, so nothing is switched on for it
    if (step.id === "screen") choose({ screen: "" });
    move(wizard.skip);
  }

  let problem = $state("");
  let busy = $state(false);

  let left = false;
  $effect(() => () => {
    left = true;
    offerUndo();
  });

  /**
   * Runs a save with everything else locked, and goes on when it answers true.
   * `here` says whether its step is still the one shown: the page may have been
   * left, or the zone deleted, while it waited.
   */
  async function attempt(action: (here: () => boolean) => Promise<boolean>): Promise<void> {
    const [from, sourceId, zoneId] = [step.id, id, step.id === "zone" ? zone?.id : ""];
    const here = (): boolean =>
      !left && step.id === from && id === sourceId && (from !== "zone" || zone?.id === zoneId);
    busy = true;
    problem = "";
    try {
      const go = await action(here);
      if (go && here()) forward();
    } catch (cause) {
      problem = cause instanceof Error ? cause.message : String(cause);
    } finally {
      busy = false;
      // Nobody is there to press on, so what it did is offered back
      if (left) offerUndo();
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
  const known = $derived(screenRows(source?.inputs.screens ?? [], screens));
  const rows = $derived(known.filter((row) => row.present));
  const row = $derived(
    rows.find((r) => r.input.id === choices.screen) ??
      rows.find((r) => r.input.enabled) ??
      rows.find((r) => screens?.find((s) => s.id === r.input.id)?.primary) ??
      rows[0],
  );
  // What was saved, also while the list is being read
  const input = $derived(source?.inputs.screens.find((s) => s.enabled));

  // Only a choice so far: it is saved with the zone, in one go that one Undo takes back
  function useScreen(): void {
    if (!source || !row) return;
    choose({ source: source.id, screen: row.input.id });
    forward();
  }

  /** What the zone's save switches on, and nothing when the choice was skipped. */
  const picked = $derived((failed ? known : rows).find((r) => r.input.id === choices.screen));
  /** The screen the zone will show, in words. */
  const screenName = $derived(
    picked?.name ?? (choices.screen ? "" : (known.find((r) => r.input.id === input?.id)?.name ?? input?.id ?? "")),
  );

  // The zone
  const candidates = $derived(screenZones($zones.doc?.zones ?? []));
  const zone = $derived(
    candidates.find((z) => z.id === choices.zone) ??
      candidates.find((z) => source && $show.doc && showsScreen(z, $show.doc, source, $live.status)) ??
      candidates[0],
  );
  const surface = $derived(zone && $show.doc ? surfaceFor(zone, $show.doc) : undefined);
  const shows = $derived(!!zone && !!source && !!$show.doc && showsScreen(zone, $show.doc, source, $live.status));
  /** The zone's save has nothing to change, as far as this page knows. */
  const settled = $derived(shows && (!picked || picked.input.id === input?.id));
  let conflicts = $state.raw<string[]>([]);
  const nameOf = (zoneId: string): string => $zones.doc?.zones.find((z) => z.id === zoneId)?.name ?? zoneId;

  const newId = (): string =>
    Array.from(crypto.getRandomValues(new Uint8Array(4)), (b) => b.toString(16).padStart(2, "0")).join("");

  // What the zone's save changed, until its Undo is offered: also what a failed one left behind
  let done: Change | undefined;
  let finished = false;

  function offerUndo(): void {
    const change = done;
    const text = finished ? "shows the screen" : "is only partly set up";
    done = undefined;
    finished = false;
    if (change && changed(change)) offer(change, `${change.zone.name} ${text}`);
  }

  function offer(change: Change, message: string): void {
    undoToast(message, () => {
      // Undo ends a retry for good
      halfway = "";
      takeBack(session, change).then(
        (left) => {
          // With a button, as one of those stays long enough to be read
          if (left.length) toast(`Undone, except: ${left.join("; ")}.`, { label: "OK", run: () => undefined });
        },
        (cause: unknown) => offer(change, `Couldn't undo all of it: ${(cause as Error).message}`),
      );
    });
  }

  /**
   * Switches the screen on, gives the zone's surface to the source, and the
   * scene its Screen effect. It notes what each part was right before.
   */
  function give(change: Change, to: Zone, from: Source, surface: Zone["surfaces"][number], screen?: ScreenInput): void {
    const [zoneId, surfaceId, role, sourceId] = [to.id, surface.id, surface.role, from.id];
    if (screen) {
      const inputs = from.inputs.screens;
      noteScreens(
        change,
        inputs.filter((s) => s.enabled).map((s) => s.id),
        screen.id,
      );
      const current = inputs.find((s) => s.id === screen.id) ?? screen;
      writeSource(session, from, (s) => (s.inputs.screens = onlyScreen(s.inputs.screens, current)));
    }
    if (!from.surfaces.includes(surfaceId)) {
      writeSource(session, from, (s) => s.surfaces.push(surfaceId));
      change.assigned = true;
    }
    const was = [...surface.sources];
    if (was[0] !== sourceId) {
      const now = [sourceId, ...was.filter((each) => each !== sourceId)];
      zones.edit(zoneId, (doc) => {
        const at = doc.zones.find((z) => z.id === zoneId)?.surfaces.find((s) => s.id === surfaceId);
        if (at) at.sources = now;
      });
      change.order = { was, now };
    }
    const before = show.value;
    const scene = before?.active[zoneId];
    show.edit(zoneId, (doc) => putScreen(doc, to, role, newId));
    const now = show.value?.active[zoneId];
    if (now && now !== scene) {
      const added = !before?.scenes.some((s) => s.id === now);
      // A first try may have added it already
      const mine = change.scene?.now === now && change.scene.copy !== undefined;
      change.scene = { was: scene, now, ...(added || mine ? { copy: "" } : {}) };
    }
  }

  /** The added scene as the node stored it, to know later whether anyone changed it. */
  function noteCopy(change: Change): void {
    if (change.scene?.copy === undefined) return;
    change.scene.copy = canonical(show.value?.scenes.find((s) => s.id === change.scene?.now));
  }

  function showHere(takeOver: boolean): void {
    if (!zone || !source || !surface) return;
    const to = zone;
    const sourceId = source.id;
    const screen = picked?.input;
    const agreed = conflicts;
    void attempt((here) =>
      inTurn(session, async () => {
        choose({ zone: to.id });
        conflicts = [];
        let before: Arrangement = [];
        let held: string[] = [];
        // First, as it may be refused: the scene is changed only for a zone that is on. Only the
        // node knows whether it is, and it changes nothing of one that is.
        const blocked = await session.run(async (client) => {
          before = arrangement(await client.get("/zones"));
          held = await activate(client, to.id, false);
          // Another zone may have taken the lights since the question
          if (!held.length || !takeOver || held.some((z) => !agreed.includes(z))) return held;
          return activate(client, to.id, true);
        });
        conflicts = blocked;
        if (blocked.length) return false;

        // What an earlier try for this zone changed, or else a new note
        if (done && (done.zone.id !== to.id || done.source !== sourceId)) offerUndo();
        const change = (done ??= { zone: { id: to.id, name: to.name }, source: sourceId, surface: "" });
        if (zones.value && canonical(arrangement(zones.value)) !== canonical(before)) {
          const on = activation(before, zones.value, to.id, held);
          change.on = {
            before,
            lit: [...new Set([...(change.on?.lit ?? []), ...on.lit])],
            waiting: [...new Set([...(change.on?.waiting ?? []), ...on.waiting])],
          };
        }
        if (!here()) {
          if (left) return false;
          throw new Error(`${to.name} was changed elsewhere meanwhile. Choose again.`);
        }
        // As they are now: the documents were read anew
        if (!zone || !source || !surface) return false;
        change.surface = surface.id;
        give(change, zone, source, surface, screen);
        // Also when this page has it all already: an earlier save may have failed
        await saveAll();
        noteCopy(change);
        finished = true;
        return true;
      }),
    );
  }

  // The capture
  $effect(() => (id ? watchSource(session, id, ["input"]) : undefined));
  const view = $derived(captureView($live.status, { id, name, local: id === LOCAL }, input?.id ?? ""));
  let asking = $state(false);
  // After a failure half way the screen is off, and nothing would be asked
  let halfway = $state("");

  function again(): void {
    if (!source) return;
    const from = source;
    const off = halfway || undefined;
    void attempt(async () => {
      asking = true;
      halfway = off ?? input?.id ?? "";
      try {
        await captureAgain(session, from, off);
        halfway = "";
      } finally {
        asking = false;
      }
      return false;
    });
  }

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
            chooseSource(id);
            forward();
          },
        };
      case "screen":
        return { label: "Use this screen", onclick: useScreen, disabled: disabled || !row };
      case "zone":
        if (!zone) return undefined;
        return {
          label: settled
            ? "Continue"
            : isOn(zone, $live.status)
              ? "Show the screen here"
              : "Turn it on and show the screen",
          onclick: () => showHere(false),
          disabled: disabled || conflicts.length > 0 || !screenName,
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

{#if asked && unread && !source}
  <p role="alert">Couldn't read the sources.</p>
  <button type="button" class="btn again" onclick={readLocal}>Try again</button>
{:else if asked && choices.source && !source}
  <p>That source isn't here any more. <a href="#/sources">Back to the sources</a></p>
{:else if asked && source}
  <!-- While it saves, nothing else can be pressed: not the choices, nor the ways out -->
  <fieldset disabled={busy} aria-busy={busy}>
    <Wizard
      title={step.title}
      step={position + 1}
      steps={steps.length}
      {...primary ? { primary } : {}}
      {...position > 0 ? { onback: () => move(wizard.back) } : {}}
      {...step.id !== "done" ? { onskip: skip, onskipall: () => move(wizard.skipAll) } : {}}
    >
      {#if step.id === "source"}
        <p>The computer whose screen the lights follow.</p>
        <Choice
          label="Computer"
          options={sources.map((s) => [s.id, sourceName(sources, s.id)] as const)}
          value={id}
          onchange={chooseSource}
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
          {#if screenName}
            <p>{screenName} of {name} is captured only while a zone that is on shows it.</p>
          {:else if choices.screen && !screens && !failed}
            <p role="status">Looking for screens…</p>
          {:else}
            <p class="warning">
              {choices.screen ? "The screen you chose can't be found." : "No screen is chosen."} Go back to choose one.
            </p>
          {/if}
          <Choice
            label="Zone"
            options={candidates.map((z) => [z.id, z.name] as const)}
            value={zone.id}
            onchange={(value) => {
              conflicts = [];
              choose({ zone: value });
            }}
          />
          {#if settled}
            <p class="note">{zone.name} shows it already.</p>
          {:else}
            <p class="note">
              Its lights on this surface follow the screen in place of what they do now. The scene it plays is copied,
              not changed.
            </p>
          {/if}
          {#if strayLights(zone, surface)}
            <p class="warning">{strayLights(zone, surface)}</p>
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
          {#if asking}
            <p>Asking again…</p>
          {:else}
            <Pill label={view.label} status={view.status} />
            <p>{view.text}</p>
          {/if}
        </div>
        {#if view.ended || asking || halfway}
          <p class="note">
            FOLO doesn't try again by itself, as someone may have refused on purpose. Trying again turns the screen's
            switch off and on, and the desktop may ask for permission anew.
          </p>
          <button type="button" class="btn again" onclick={again}>Try again</button>
        {/if}
        {#if view.settings}
          <PrivacySetting uri={view.settings} source={id === LOCAL ? "" : name} />
        {/if}
      {:else if step.id === "bars"}
        <p>Films often have black bars. Leaving them out keeps the lights on the picture.</p>
        {#if input}
          <Choice label="Black bars" options={PRESETS} value={input.black_bars.preset} onchange={preset} />
        {/if}
        <p class="note">This is a setting of the screen: Undo of the setup leaves it as it is.</p>
        {#if bars && surface}
          <BarsPreview {bars} resolution={surface.resolution} />
        {:else}
          <p class="note" role="status">The bars are shown here while the screen is captured. {view.text}</p>
        {/if}
      {:else}
        <p>
          {outcome(view, { source: name, zone: shows ? zone?.name : undefined, screen: input?.id ?? "" })}
        </p>
        <p class="note">The screen's settings are in Sources, and the zone's scene is in Scenes.</p>
      {/if}
      {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
    </Wizard>
  </fieldset>
{:else if asked}
  <p>There is no source to capture a screen with.</p>
{:else}
  <p role="status">Looking for the sources…</p>
{/if}

<style>
  fieldset {
    display: contents;
  }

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
