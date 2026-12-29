<!--
  The screen-sync wizard (docs/architecture/ui.md#wizards): the screen, the zone
  that shows it, the operating system's permission and the black bars. Where it
  was left is remembered, and opening it again goes on from there.
-->
<script lang="ts">
  import { holdFocus } from "../../a11y/focus";
  import { ApiError } from "../../api/client";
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
  import Wizard from "../Wizard.svelte";
  import * as wizard from "../wizard";
  import { captureAgain } from "./again";
  import BarsPreview from "./BarsPreview.svelte";
  import PrivacySetting from "./PrivacySetting.svelte";
  import {
    captureView,
    isOn,
    NOTHING,
    outcome,
    screenZones,
    showsScreen,
    stepsFor,
    strayLights,
    alsoCaptured,
    surfaceFor,
    wizardHref,
    type Choices,
    type Preset,
  } from "./screen";
  import { newSetup, report, save, type Plan, type Setup } from "./save";
  import { inTurn } from "./turns";
  import { changed, takeBack, undoneText, type Change } from "./undo";

  interface Props {
    session: Session;
    /** The source it was opened from; empty for the one it was left at. */
    source?: string;
    /** What leaving it unfinished is called. */
    leave?: string;
    /** Finished, or left for later. */
    onclose: () => void;
  }

  let { session, source: given = "", leave, onclose }: Props = $props();

  // svelte-ignore state_referenced_locally
  const { live, show, zones, sources: saved } = session;

  const PRESETS = [
    ["auto", "Detect", "Finds the bars in the picture"],
    ["off", "Off", "Uses the whole screen"],
    ["21:9", "21:9", "Always leaves out the bars of a wide film"],
    ["4:3", "4:3", "Always leaves out the bars of an old show"],
  ] as const satisfies readonly (readonly [Preset, string, string])[];

  const ALSO =
    "also on this zone, with a screen switched on. That screen is captured too while the zone is on. " +
    "To stop that, switch it off in Sources.";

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
    // An unfinished one stays with its message, whatever step is shown
    if (finished || progress.closed) offerUndo();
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
    // What a save that is still running comes to is told when it ends
    if (!busy) offerUndo();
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
    const rescue = holdFocus();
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
      else void rescue();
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
  /** Whose screens are captured for the zone beside the one chosen: they keep their place on it. */
  const others = $derived(
    surface
      ? alsoCaptured(surface, sources, id)
          .map((s) => sourceName(sources, s.id))
          .join(", ")
      : "",
  );
  /** The zone's save has nothing to change, as far as this page knows. */
  const settled = $derived(shows && (!picked || picked.input.id === input?.id));
  let conflicts = $state.raw<string[]>([]);
  const nameOf = (zoneId: string): string => $zones.doc?.zones.find((z) => z.id === zoneId)?.name ?? zoneId;

  // The setup that is under way, with all it has changed: kept over every try, until it is
  // finished, undone or left. A new one would take the half of it for what was there before
  let setup = $state.raw<Setup | undefined>(undefined);
  /** What a failed save has done and not done. */
  let unfinished = $state("");
  let finished = false;

  /** Hands the Undo over to a message, which outlives this page. */
  function offerUndo(): void {
    if (setup && changed(setup.change)) {
      const { change, stored, captured } = setup;
      const text = finished
        ? `${change.zone.name} shows the screen`
        : stored.size
          ? `${change.zone.name} is only partly set up${captured ? `, and ${captured} is captured for it` : ""}`
          : `The setup of ${change.zone.name} wasn't saved`;
      offer(change, text);
    }
    setup = undefined;
    unfinished = "";
    finished = false;
  }

  function offer(change: Change, message: string): void {
    undoToast(message, () => {
      // Undo ends a retry for good
      halfway = "";
      void takeBack(session, change).then((undone) => {
        const text = undoneText(undone);
        if (undone.failed.length) offer(change, text);
        // With a button, as one of those stays long enough to be read
        else if (text) toast(text, { label: "OK", run: () => undefined });
      });
    });
  }

  /** Undo of an unfinished setup, on this page. */
  function undoHere(): void {
    if (!setup) return;
    const { change } = setup;
    void attempt(async () => {
      const undone = await takeBack(session, change);
      const text = undoneText(undone);
      if (undone.failed.length) unfinished = text;
      else {
        setup = undefined;
        unfinished = "";
        if (text) toast(text, { label: "OK", run: () => undefined });
      }
      return false;
    });
  }

  function showHere(): void {
    if (!zone || !source || !surface) return;
    if (setup && (setup.change.zone.id !== zone.id || setup.change.source !== source.id)) {
      problem = `Undo the setup of ${setup.change.zone.name} first.`;
      return;
    }
    const mine = setup ?? newSetup(zone, source.id);
    const plan: Plan = {
      source,
      sourceName: name,
      takeOver: conflicts,
      screenName: (each) => known.find((r) => r.input.id === each)?.name ?? each,
      ...(picked ? { screen: { input: picked.input, name: picked.name } } : {}),
    };
    choose({ zone: zone.id });
    conflicts = [];
    void attempt((here) =>
      inTurn(session, async () => {
        try {
          conflicts = await save(session, mine, plan, here);
          if (conflicts.length) return false;
          setup = mine;
          finished = true;
          return true;
        } catch (cause) {
          const text = await report(session, mine, plan, cause);
          if (!changed(mine.change)) throw new Error(text, { cause });
          setup = mine;
          unfinished = text;
          return false;
        }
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
          label: setup
            ? "Try again"
            : settled
              ? "Continue"
              : isOn(zone, $live.status)
                ? "Show the screen here"
                : "Turn it on and show the screen",
          onclick: showHere,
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
  <p>That source isn't here any more. <a class="link" href="#/sources">Back to the sources</a></p>
{:else if asked && source}
  <!-- While it saves, nothing else can be pressed: not the choices, nor the ways out -->
  <fieldset disabled={busy} aria-busy={busy}>
    <Wizard
      title={step.title}
      step={position + 1}
      steps={steps.length}
      {...primary ? { primary } : {}}
      {...position > 0 ? { onback: () => move(wizard.back) } : {}}
      {...leave ? { leave } : {}}
      {...step.id !== "done" ? { onskip: skip, onskipall: () => move(wizard.skipAll) } : {}}
    >
      {#if step.id === "source"}
        <p>The computer whose screen the lights follow.</p>
        <fieldset disabled={!!setup}>
          <Choice
            label="Computer"
            options={sources.map((s) => [s.id, sourceName(sources, s.id)] as const)}
            value={id}
            onchange={chooseSource}
          />
        </fieldset>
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
          <!-- One setup at a time: another zone comes after this one is finished or undone -->
          <fieldset disabled={!!setup}>
            <Choice
              label="Zone"
              options={candidates.map((z) => [z.id, z.name] as const)}
              value={zone.id}
              onchange={(value) => {
                conflicts = [];
                choose({ zone: value });
              }}
            />
          </fieldset>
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
          {#if others}
            <p class="warning">{others}: {ALSO}</p>
          {/if}
          {#if conflicts.length}
            <ConfirmChange
              summary={`${conflicts.map(nameOf).join(", ")} drives some of these lights. Turning this zone on turns ${conflicts.length === 1 ? "it" : "them"} off.`}
              confirm="Take over"
              {busy}
              onconfirm={showHere}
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
        {#if others && shows}
          <p class="warning">{others}: {ALSO}</p>
        {/if}
        <p class="note">The screen's settings are in Sources, and the zone's scene is in Scenes.</p>
      {/if}
      {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
      {#if unfinished}
        <div class="unfinished">
          <p class="problem" role="alert">{unfinished}</p>
          <button type="button" class="btn again" onclick={undoHere}>Undo</button>
        </div>
      {/if}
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

  .unfinished {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .problem {
    color: var(--err-text);
  }
</style>
