<!-- Where a light is, as numbers: what dragging it on the map does, from the keyboard. -->
<script lang="ts">
  import { tick } from "svelte";

  import { partName, partsOf, placeAt, placeOf, reach, SNAP_M, type Bounds, type Target } from "../canvas/zonemap";

  interface Props {
    light: Target;
    bounds: Bounds;
    onchange: (light: Target) => void;
  }

  let { light, bounds, onchange }: Props = $props();

  // A line by each of its points; anything else, and a line that has none, as a whole
  const parts = $derived(partsOf(light).length > 1 ? partsOf(light).slice(1) : [-1]);
  const AXES = [
    ["x", "left to right"],
    ["y", "back to front"],
  ] as const;

  function title(part: number): string {
    const name = partName(light, part) || "position";
    return name.charAt(0).toUpperCase() + name.slice(1);
  }

  async function typed(input: HTMLInputElement, part: number, axis: "x" | "y"): Promise<void> {
    const value = input.valueAsNumber;
    if (Number.isFinite(value)) onchange(placeAt(light, part, { ...placeOf(light, part), [axis]: value }, bounds));
    // What was taken, which the room and the 5 cm steps may have changed
    await tick();
    input.value = placeOf(light, part)[axis].toFixed(2);
  }
</script>

{#each parts as part (part)}
  <div class="row" role="group" aria-label={`${title(part)} of ${light.name}`}>
    <span class="name">{title(part)}</span>
    {#each AXES as [axis, way] (axis)}
      <label>
        <span>{way}, m</span>
        <input
          type="number"
          step={SNAP_M}
          min={-reach(bounds[axis])}
          max={reach(bounds[axis])}
          value={placeOf(light, part)[axis].toFixed(2)}
          onchange={(event) => void typed(event.currentTarget, part, axis)}
        />
      </label>
    {/each}
  </div>
{/each}

<style>
  .row,
  label {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .name {
    min-width: 60px;
  }

  label span {
    color: var(--muted);
    font-size: 12.5px;
  }

  input {
    width: 84px;
    min-height: 32px;
    padding: 4px 6px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: 12.5px var(--mono);
  }

  @media (pointer: coarse) {
    input {
      min-height: 48px;
    }
  }
</style>
