<!-- Zones and their setup: type, lights, placement, test (docs/architecture/ui.md#zone-setup). -->
<script lang="ts">
  import { untrack } from "svelte";

  import { focusHeading, holdFocus } from "../a11y/focus";
  import type { Zone } from "../api/types";
  import Choice from "../components/Choice.svelte";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import Panel from "../components/Panel.svelte";
  import ConfirmChange from "../devices/ConfirmChange.svelte";
  import type { Session } from "../stores/session";
  import { toast, undoToast } from "../stores/toasts";
  import AddLights from "./AddLights.svelte";
  import { activate, BOUNDS, newZone, TYPES, type ZoneType } from "./draft";
  import { layOut, type Candidate } from "./lights";
  import Placement from "./Placement.svelte";
  import TestPatterns from "./TestPatterns.svelte";
  import ZoneLight from "./ZoneLight.svelte";

  interface Props {
    session: Session;
    /** A zone to open straight away, by id. */
    initial?: string;
  }

  let { session, initial = "" }: Props = $props();

  // svelte-ignore state_referenced_locally
  const zones = session.zones;
  // svelte-ignore state_referenced_locally
  const documents = session.providers;

  type Step = "list" | "type" | "lights" | "place";

  // svelte-ignore state_referenced_locally
  let step = $state<Step>(initial ? "place" : "list");
  let type = $state<ZoneType>("music");
  let name = $state("");
  let chosen = $state.raw<Candidate[]>([]);
  // svelte-ignore state_referenced_locally
  let editing = $state(initial);
  let creating = $state(false);
  let conflicts = $state.raw<string[]>([]);

  // Each step starts at its title; the list, at what led away from it
  let page: HTMLElement;
  let was = untrack(() => step);
  $effect(() => {
    if (step === was) return;
    was = step;
    const from = editing ? `[data-zone="${CSS.escape(editing)}"]` : ".start";
    const back = step === "list" ? page.querySelector<HTMLElement>(from) : null;
    if (back) back.focus();
    else focusHeading(page);
  });

  const all = $derived($zones.doc?.zones ?? []);
  const zone = $derived(all.find((z) => z.id === editing));
  const nameOf = (id: string): string => all.find((z) => z.id === id)?.name ?? id;
  const failed = (what: string, cause: unknown): void => toast(`${what}: ${(cause as Error).message}`);

  function begin(): void {
    type = "music";
    name = "";
    chosen = [];
    editing = "";
    step = "type";
  }

  function open(id: string): void {
    editing = id;
    conflicts = [];
    step = "place";
  }

  async function create(): Promise<void> {
    creating = true;
    try {
      const body = newZone(name, type, layOut(chosen, BOUNDS));
      const made = await session.run((client) => client.post("/zones", { body }));
      if (made) open((made as Zone).id);
    } catch (cause) {
      failed("Couldn't create the zone", cause);
    }
    creating = false;
  }

  async function turnOn(id: string, takeOver: boolean): Promise<void> {
    try {
      conflicts = await session.run((client) => activate(client, id, takeOver));
      if (!conflicts.length) {
        toast(`${nameOf(id)} is on`);
        step = "list";
      }
    } catch (cause) {
      failed("Couldn't turn it on", cause);
    }
  }

  async function remove(target: Zone): Promise<void> {
    const copy = structuredClone($state.snapshot(target)) as Zone;
    const refocus = holdFocus();
    try {
      await session.run((client) => client.delete("/zones/{id}", { path: { id: copy.id } }));
    } catch (cause) {
      failed("Couldn't delete it", cause);
      return;
    }
    step = "list";
    void refocus(() => page.querySelector<HTMLElement>(".start"));
    undoToast(`Deleted ${copy.name}`, () => {
      // Whole, so the node makes no new defaults; off, so it takes no lights back unasked
      void session
        .run((client) => client.post("/zones", { body: { ...copy, active: false } }))
        .catch((cause: unknown) => failed("Couldn't bring it back", cause));
    });
  }
</script>

<div class="page" bind:this={page}>
  {#if step === "list"}
    <div class="cards">
      {#each all as item (item.id)}
        <Panel title={item.name}>
          <p class="note">
            {item.targets.length} light{item.targets.length === 1 ? "" : "s"} · {item.active ? "On" : "Off"}
          </p>
          <div class="row">
            <button type="button" class="btn" data-zone={item.id} onclick={() => open(item.id)}>Edit</button>
            <ConfirmButton label="Delete" confirm="Delete zone" onconfirm={() => void remove(item)} />
          </div>
        </Panel>
      {:else}
        <Panel title="Nothing set up yet"><p>A zone is a set of lights and where they are in the room.</p></Panel>
      {/each}
    </div>
    <button type="button" class="btn start" onclick={begin}>Set up a new zone</button>
  {:else if step === "type"}
    <Panel title="What is this zone for?">
      <Choice
        label="Zone type"
        options={TYPES.map(([id, text, title]) => [id, text, title] as const)}
        value={type}
        onchange={(t) => (type = t)}
      />
      <p class="note">{TYPES.find(([id]) => id === type)?.[2]}</p>
      <input aria-label="Zone name" placeholder="Name" maxlength="64" bind:value={name} />
      <div class="row">
        <button type="button" class="btn" onclick={() => (step = "list")}>Cancel</button>
        <button type="button" class="btn" disabled={!name.trim()} onclick={() => (step = "lights")}>Next</button>
      </div>
    </Panel>
  {:else if step === "lights"}
    <Panel title="Add lights">
      <AddLights
        client={session.client}
        providers={$documents.doc?.providers ?? []}
        {chosen}
        onchange={(next) => (chosen = next)}
      />
      <div class="row">
        <button type="button" class="btn" onclick={() => (step = "type")}>Back</button>
        <button type="button" class="btn" disabled={!chosen.length || creating} onclick={() => void create()}>
          Save and place
        </button>
      </div>
    </Panel>
  {:else if zone}
    <!-- The map and the picked light; beside them, what is the whole zone's -->
    <div class="panes">
      <Panel title={`Place the lights of ${zone.name}`}>
        {#key zone.id}
          <Placement {session} {zone} />
        {/key}
      </Panel>
      <div class="pane">
        <Panel title="Ambient light">
          {#key zone.id}
            <ZoneLight {session} {zone} />
          {/key}
        </Panel>
        <Panel title="Test">
          {#key zone.id}
            <TestPatterns {session} {zone} />
          {/key}
        </Panel>
      </div>
    </div>
    <div class="row">
      <button type="button" class="btn" onclick={() => (step = "list")}>Back to the zones</button>
      <button type="button" class="btn" onclick={() => void turnOn(zone.id, false)}>Turn the zone on</button>
    </div>
    {#if conflicts.length}
      <ConfirmChange
        summary={`${conflicts.map(nameOf).join(", ")} drives some of these lights. Turning this zone on turns ${conflicts.length === 1 ? "it" : "them"} off.`}
        confirm="Take over"
        onconfirm={() => void turnOn(zone.id, true)}
        oncancel={() => (conflicts = [])}
      />
    {/if}
    <p class="note">Next, choose a scene for the zone.</p>
  {:else}
    <Panel><p>That zone is gone.</p></Panel>
    <button type="button" class="btn start" onclick={() => (step = "list")}>Back to the zones</button>
  {/if}
</div>

<style>
  .page {
    display: flex;
    flex-direction: column;
    gap: var(--gap);
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .start {
    align-self: flex-start;
  }

  input {
    min-height: 40px;
    padding: 4px 8px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
