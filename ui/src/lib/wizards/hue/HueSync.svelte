<!-- A zone's Hue sync: its mode, and the steps to the area, the conflicts and the
     preview (docs/integrations/hue.md#screens). -->
<script lang="ts">
  import { onMount } from "svelte";

  import { focusLost } from "../../a11y/focus";
  import type { Zone } from "../../api/types";
  import Choice from "../../components/Choice.svelte";
  import Panel from "../../components/Panel.svelte";
  import { addressOf } from "../../devices/providers";
  import type { Session } from "../../stores/session";
  import Wizard from "../Wizard.svelte";
  import {
    bridgesFor,
    conflictTitle,
    createSync,
    heldBy,
    MODES,
    REST,
    sideText,
    usedBy,
    type Mode,
    type SyncState,
  } from "./sync";

  let { session, zone }: { session: Session; zone: Zone } = $props();

  // svelte-ignore state_referenced_locally
  const documents = session.providers;
  // svelte-ignore state_referenced_locally
  const zones = session.zones;

  const providers = $derived($documents.doc?.providers ?? []);
  const all = $derived($zones.doc?.zones ?? []);
  const bridges = $derived(bridgesFor(zone, providers));
  const mode = $derived(zone.hue_sync.mode);
  const holder = $derived(heldBy(all, zone));

  let sync = $state.raw<SyncState>(REST);
  // svelte-ignore state_referenced_locally
  const steps = createSync(
    {
      client: session.client,
      zone: () => zone,
      providers: () => providers,
      zones: () => all,
      async store(hue_sync) {
        zones.edit(zone.id, (doc) => {
          const target = doc.zones.find((z) => z.id === zone.id);
          if (target) target.hue_sync = hue_sync;
        });
        if (!(await zones.flush())) throw new Error($zones.error?.message ?? "the change couldn't be saved");
      },
      async stored() {
        const now = (await session.client.get("/zones/{id}", { path: { id: zone.id } })) as Zone;
        return now.hue_sync;
      },
      run: (action) => session.run(action),
    },
    (next) => (sync = next),
  );
  // Its conflicts are only in the node's log until someone looks
  onMount(() => void steps.check());

  // Its wizard takes the panel's place, and the focus back to the mode when it goes
  let place: HTMLElement;
  let wasOpen = false;
  $effect(() => {
    const open = sync.stage !== "idle";
    if (wasOpen && !open && focusLost()) place.querySelector<HTMLElement>('[aria-pressed="true"]')?.focus();
    wasOpen = open;
  });

  let hint = $state("");

  function pick(next: Mode): void {
    hint = "";
    if (next === mode) return;
    if (next === "off") void steps.off();
    else if (sync.busy) hint = "One moment: the last change isn't done yet.";
    // The node forgets what was last synced when it is off, so the preview is right
    else if (mode !== "off") {
      hint =
        "Switch it to Off first, then choose the new way. It stays off if you stop halfway, and FOLO then asks about what differs.";
    } else void steps.begin(next);
  }

  const open = $derived(sync.answer?.conflicts.filter((c) => !sync.sides[c.key]).length ?? 0);
  const changes = $derived(sync.changes);
  const nothing = $derived(!!changes && !changes.zone.length && !changes.bridge.length);
  const chosen = $derived(sync.area ? !usedBy(all, zone, sync.area) : sync.mode === "export");

  const title = $derived(
    sync.stage === "area" ? "Which Hue area?" : sync.stage === "conflicts" ? "Both sides changed" : "What will change",
  );
  const primary = $derived(
    sync.stage === "preview"
      ? { label: mode === "off" ? "Turn sync on" : "Sync now", onclick: () => void steps.apply(), disabled: sync.busy }
      : {
          label: "Show what changes",
          onclick: () => void steps.preview(),
          disabled: sync.busy || (sync.stage === "area" ? !chosen || !bridges.length : open > 0),
        },
  );
</script>

<div class="place" bind:this={place}>
  {#if sync.stage !== "idle"}
    <Wizard
      {title}
      step={sync.stage === "area" ? 1 : 2}
      steps={2}
      {primary}
      {...!sync.applying && sync.stage !== "area" && !(sync.stage === "conflicts" && mode !== "off")
        ? { onback: steps.back }
        : {}}
      {...sync.applying ? {} : { onskip: steps.cancel }}
      skip="Cancel"
    >
      <p class="note" role="status">{sync.applying ? "Syncing…" : sync.busy ? "Asking the bridge…" : ""}</p>
      {#if sync.stage === "area"}
        <p>{MODES.find(([id]) => id === sync.mode)?.[2]}</p>
        {#if bridges.length > 1}
          <Choice
            label="Bridge"
            options={bridges.map((b) => [b.id, `${b.name} · ${addressOf(b)}`] as const)}
            value={sync.instance}
            onchange={(id) => void steps.bridge(id)}
          />
        {/if}
        {#if !bridges.length}
          <p>Pair a Hue bridge on the Devices page first.</p>
        {:else if !sync.busy && !sync.areas.length && !sync.error && sync.mode !== "export"}
          <p>This bridge has no entertainment area. Make one in the Hue app, or export this zone to make one.</p>
        {/if}
        <fieldset>
          <legend>Hue area</legend>
          {#if sync.mode === "export"}
            <label>
              <input type="radio" name="hue-area" checked={!sync.area} onchange={() => steps.area("")} />
              Make a new area
            </label>
          {/if}
          {#each sync.areas as each (each.id)}
            {const other = $derived(usedBy(all, zone, each.id))}
            <label>
              <input
                type="radio"
                name="hue-area"
                disabled={!!other}
                checked={sync.area === each.id}
                onchange={() => steps.area(each.id)}
              />
              {each.name}
              <span class="note">
                {other
                  ? `synced with the zone ${other.name}`
                  : `${each.lights.length} light${each.lights.length === 1 ? "" : "s"}`}
              </span>
            </label>
          {/each}
        </fieldset>
      {:else if sync.stage === "conflicts"}
        <p>FOLO and the Hue area differ here. Nothing is written until you choose which one to keep for each.</p>
        {#each sync.answer?.conflicts ?? [] as conflict (conflict.key)}
          {const what = $derived(conflictTitle(conflict, zone, sync.names))}
          <fieldset>
            <legend>{what}</legend>
            {#each ["folo", "hue"] as const as side (side)}
              <label>
                <input
                  type="radio"
                  name={`conflict-${conflict.key}`}
                  checked={sync.sides[conflict.key] === side}
                  onchange={() => steps.side(conflict.key, side)}
                />
                <span class="side">{side === "folo" ? "FOLO" : "Hue"}</span>
                {sideText(conflict, side, zone)}
              </label>
            {/each}
          </fieldset>
        {/each}
      {:else if changes}
        {#if nothing}
          <p>Nothing changes now: both sides are the same already.</p>
        {/if}
        {#if changes.zone.length}
          <h3>In this zone</h3>
          <ul>
            {#each changes.zone as change, i (i)}<li>{change}</li>{/each}
          </ul>
        {/if}
        {#if changes.bridge.length}
          <h3>{changes.area ? `In the Hue area “${changes.area}”` : "On the bridge"}</h3>
          <ul>
            {#each changes.bridge as change, i (i)}<li>{change}</li>{/each}
          </ul>
        {/if}
        <p class="note">
          Only this zone's Hue lights are synced. {MODES.find(([id]) => id === sync.mode)?.[2]}
        </p>
      {/if}
      {#if sync.error}<p class="error" role="alert">{sync.error}</p>{/if}
    </Wizard>
  {:else if bridges.length || mode !== "off"}
    <Panel title="Hue sync">
      <Choice
        label="Hue sync"
        options={MODES.map(([id, text, about]) => [id, text, about] as const)}
        value={mode}
        onchange={pick}
      />
      <p class="note">{MODES.find(([id]) => id === mode)?.[2]}</p>
      {#if hint}<p class="warn" role="alert">{hint}</p>{/if}
      {#if holder}
        <p class="warn" role="alert">
          This zone and {holder.name} are linked to the same Hue area, so FOLO syncs neither of them. Switch one of them to
          Off.
        </p>
      {/if}
      {#if sync.error}<p class="error" role="alert">{sync.error}</p>{/if}
      <p class="note" role="status">{sync.busy ? "Asking the bridge…" : sync.note}</p>
      {#if sync.unsettled}
        <p class="warn">The zone and its Hue area changed in different ways. Nothing is synced until you choose.</p>
        <button type="button" class="btn check" onclick={steps.settle}>Choose what to keep</button>
      {/if}
      {#if sync.failed}
        <button type="button" class="btn check" disabled={sync.busy} onclick={() => void steps.again()}>
          Try again
        </button>
      {/if}
      {#if mode !== "off" && !holder}
        <button type="button" class="btn check" disabled={sync.busy} onclick={() => void steps.check()}>
          Check now
        </button>
      {/if}
    </Panel>
  {/if}
</div>

<style>
  .place {
    display: contents;
  }

  fieldset {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding: 8px 12px;
    border: 1px solid var(--line-2);
    border-radius: var(--radius-row);
  }

  label {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    min-height: 48px;
  }

  h3 {
    font-size: 13px;
  }

  ul {
    margin: 0;
    padding-left: 18px;
  }

  .side {
    min-width: 44px;
    font-weight: 650;
  }

  .check {
    align-self: flex-start;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warn {
    color: var(--warn);
    font-size: 12.5px;
  }

  .error {
    color: var(--err-text);
  }
</style>
