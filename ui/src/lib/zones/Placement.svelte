<!-- The room from above: drag the lights, set heights and wiring, fix a strip's direction. -->
<script lang="ts">
  import ZoneMap from "../canvas/ZoneMap.svelte";
  import { withPath } from "../canvas/zonemap";
  import type { components } from "../api/schema";
  import type { Zone } from "../api/types";
  import Choice from "../components/Choice.svelte";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import type { Session } from "../stores/session";
  import { undoToast } from "../stores/toasts";
  import { heightOf, heights, reverse, rotate, setHeight } from "./fixes";
  import LedCount from "./LedCount.svelte";
  import type { Target } from "./lights";
  import ReferenceObject from "./ReferenceObject.svelte";
  import { playedRoles, referenceBack, removeTarget, targetBack, withReference, type Reference } from "./zone-edit";

  let { session, zone }: { session: Session; zone: Zone } = $props();

  // svelte-ignore state_referenced_locally
  const show = session.show;

  let selected = $state<string | null>(null);
  /** The next drag on the map draws the selected line. */
  let drawing = $state(false);
  const current = $derived(zone.targets.find((t) => t.id === selected));

  const write = (change: (zone: Zone) => Zone): void =>
    session.zones.edit(zone.id, (doc) => {
      doc.zones = doc.zones.map((z) => (z.id === zone.id ? change(z) : z));
    });
  const put = (next: Target): void =>
    write((z) => ({ ...z, targets: z.targets.map((t) => (t.id === next.id ? next : t)) }));

  function select(id: string | null): void {
    selected = id;
    drawing = false;
  }

  function draw(points: { x: number; y: number }[]): void {
    const next = current && withPath(current, points);
    if (!current || !next) return;
    const before = $state.snapshot(current) as Target;
    drawing = false;
    put(next);
    undoToast(`Drew ${next.name}`, () => put(before));
  }

  function remove(light: Target): void {
    const before = $state.snapshot(zone) as Zone;
    write((z) => removeTarget(z, light.id, playedRoles($show.doc, z.id)));
    select(null);
    undoToast(`Took ${light.name} out of ${zone.name}`, () => write((z) => targetBack(z, before, light.id)));
  }

  function arrange(reference: Reference, said?: string): void {
    const before = $state.snapshot(zone) as Zone;
    write((z) => withReference(z, reference));
    if (said) undoToast(said, () => write((z) => referenceBack(z, before)));
  }

  function wire(change: Partial<components["schemas"]["Wiring"]>): void {
    const g = current?.geometry;
    if (current && g?.kind === "grid") put({ ...current, geometry: { ...g, wiring: { ...g.wiring, ...change } } });
  }

  const arrows = (target: Target): string =>
    target.geometry.kind === "line" ? ` · ${target.geometry.count} LEDs` : "";
</script>

<ZoneMap
  bounds={zone.bounds}
  reference={zone.reference}
  targets={zone.targets}
  {selected}
  onselect={select}
  onchange={put}
  onreference={(reference) => arrange(reference)}
  ondraw={drawing ? draw : undefined}
  startDrag={() => session.drag()}
/>

<div role="group" aria-label="Lights in the zone" class="row">
  {#each zone.targets as light (light.id)}
    <button type="button" class="btn" aria-pressed={light.id === selected} onclick={() => select(light.id)}>
      {light.name}{arrows(light)}
    </button>
  {/each}
</div>

{#if current}
  <label class="row">
    <span>Height (m)</span>
    <input
      type="range"
      min="0"
      max={zone.bounds.z}
      step="0.05"
      value={heightOf(current)}
      onchange={(e) => put(setHeight(current, Number(e.currentTarget.value), zone.bounds))}
    />
    <span class="mono">{heightOf(current).toFixed(2)}</span>
  </label>
  <Choice
    label="Snap the height to"
    options={heights(zone.bounds).map(([name, z]) => [z, name] as const)}
    value={heightOf(current)}
    onchange={(z) => put(setHeight(current, z, zone.bounds))}
  />
  {#if current.geometry.kind === "line" || current.geometry.kind === "grid"}
    <div class="row">
      <button type="button" class="btn" onclick={() => put(reverse(current))}>Reverse direction</button>
      <button type="button" class="btn" onclick={() => put(rotate(current))}>Turn a quarter</button>
      {#if current.geometry.kind === "line"}
        <button type="button" class="btn" aria-pressed={drawing} onclick={() => (drawing = !drawing)}>
          Draw its line
        </button>
        <LedCount {session} {zone} light={current} />
      {/if}
    </div>
  {/if}
  {#if drawing}
    <p class="note" role="status">
      Draw on the map where the strip runs, from its power side to its end. It takes the place of the line it has now.
    </p>
  {/if}
  {#if current.geometry.kind === "grid"}
    {const wiring = $derived(current.geometry.wiring)}
    <Choice
      label="First LED"
      options={[
        ["top_left", "Top left"],
        ["top_right", "Top right"],
        ["bottom_left", "Bottom left"],
        ["bottom_right", "Bottom right"],
      ] as const}
      value={wiring.start}
      onchange={(start) => wire({ start })}
    />
    <Choice
      label="Wired along"
      options={[
        ["row", "Rows"],
        ["column", "Columns"],
      ] as const}
      value={wiring.order}
      onchange={(order) => wire({ order })}
    />
    <button
      type="button"
      class="btn"
      aria-pressed={wiring.serpentine}
      onclick={() => wire({ serpentine: !wiring.serpentine })}
    >
      Zigzag wiring
    </button>
  {/if}
  <div class="row">
    <ConfirmButton
      label="Take out of the zone"
      confirm="Take it out?"
      about={current.name}
      onconfirm={() => remove(current)}
    />
  </div>
{:else}
  <p class="note">Pick a light on the map or in the list.</p>
{/if}

<ReferenceObject {zone} startDrag={() => session.drag()} onchange={arrange} />

<style>
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  input[type="range"] {
    flex: 1 1 200px;
    min-height: 40px;
  }

  button[aria-pressed="true"] {
    border-color: var(--accent);
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
