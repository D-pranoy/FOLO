<!-- The room from above: drag the lights, set heights and wiring, fix a strip's direction. -->
<script lang="ts">
  import ZoneMap from "../canvas/ZoneMap.svelte";
  import type { components } from "../api/schema";
  import type { Zone } from "../api/types";
  import Choice from "../components/Choice.svelte";
  import type { Session } from "../stores/session";
  import { heightOf, heights, reverse, rotate, setHeight } from "./fixes";
  import type { Target } from "./lights";
  import LightPosition from "./LightPosition.svelte";

  let { session, zone }: { session: Session; zone: Zone } = $props();

  let selected = $state<string | null>(null);
  const current = $derived(zone.targets.find((t) => t.id === selected));

  function put(next: Target): void {
    session.zones.edit(zone.id, (doc) => {
      const found = doc.zones.find((z) => z.id === zone.id);
      if (found) found.targets = found.targets.map((t) => (t.id === next.id ? next : t));
    });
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
  onselect={(id) => (selected = id)}
  onchange={put}
  startDrag={() => session.drag()}
/>

<div role="group" aria-label="Lights in the zone" class="row">
  {#each zone.targets as light (light.id)}
    <button type="button" class="btn" aria-pressed={light.id === selected} onclick={() => (selected = light.id)}>
      {light.name}{arrows(light)}
    </button>
  {/each}
</div>

{#if current}
  {#key current.id}
    <LightPosition light={current} bounds={zone.bounds} onchange={put} />
  {/key}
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
    </div>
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
{:else}
  <p class="note">Pick a light on the map or in the list.</p>
{/if}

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
