<!-- Recolour every segment of a part of the spectrum at once (parity checklist §8). -->
<script lang="ts">
  import { fmtHz } from "../canvas/paint";
  import { COLOUR_RANGES, segmentsIn } from "../logic/colour-ranges";
  import type { Segment } from "../logic/segment";
  import PaletteEditor from "./PaletteEditor.svelte";

  interface Props {
    segments: readonly Segment[];
    palettes: ReadonlyMap<string, readonly string[]>;
    onchange: (segments: Segment[]) => void;
  }

  let { segments, palettes, onchange }: Props = $props();

  const hz = (lo: number, hi: number): string => {
    if (hi === Infinity) return lo ? `above ${fmtHz(lo)}` : "every range";
    return lo ? `${fmtHz(lo)}–${fmtHz(hi)}` : `below ${fmtHz(hi)}`;
  };

  const rows = $derived(
    COLOUR_RANGES.map(([label, lo, hi]) => {
      const within = segmentsIn(segments, lo, hi);
      const colors = within[0]?.palette ?? [];
      return {
        label,
        range: hz(lo, hi),
        within,
        colors,
        mixed: within.some((s) => s.palette.join() !== colors.join()),
      };
    }),
  );

  function recolour(within: readonly Segment[], colors: readonly string[]): void {
    const ids = new Set(within.map((s) => s.id));
    onchange(segments.map((s) => (ids.has(s.id) ? { ...s, palette: [...colors] } : s)));
  }
</script>

<p class="note">
  Recolor every segment in a part of the spectrum at once. A segment belongs to the range its frequency band is centered
  in.
</p>
{#each rows as row (row.label)}
  <div class={["range", { empty: !row.within.length }]}>
    <div class="head">
      <strong>{row.label}</strong>
      <small>{row.range} · {row.within.length} segment{row.within.length === 1 ? "" : "s"}</small>
    </div>
    {#if row.within.length}
      <PaletteEditor
        label={row.label}
        compact
        colors={row.colors}
        {palettes}
        onchange={(colors) => recolour(row.within, colors)}
      />
    {/if}
    {#if row.mixed}
      <p class="note">These segments have different colors. Changing them here gives them all the colors shown.</p>
    {/if}
  </div>
{/each}

<style>
  .range {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 8px 10px;
    background: var(--panel-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-row);
  }

  .empty {
    opacity: 0.5;
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 8px;
  }

  small,
  .note {
    color: var(--muted);
    font-size: 12px;
  }
</style>
