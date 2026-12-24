<!--
  The black bars the capture agent reports, over the zone's surface. It is
  drawn from four numbers: no picture of the screen reaches this page (ADR-0037 D9).
-->
<script lang="ts">
  import { barsText, picture, type Bars } from "./screen";

  interface Props {
    bars: Bars;
    /** The surface's cells. */
    resolution: { width: number; height: number };
  }

  let { bars, resolution }: Props = $props();

  const inside = $derived(picture(bars));
  const share = (v: number): string => `${v * 100}%`;
</script>

<div class="surface" role="img" aria-label={barsText(bars)} style:aspect-ratio={resolution.width / resolution.height}>
  <div
    class="picture"
    style:left={share(inside.left)}
    style:top={share(inside.top)}
    style:width={share(inside.width)}
    style:height={share(inside.height)}
  >
    <span>Picture</span>
  </div>
</div>
<p class="note" aria-hidden="true">{barsText(bars)}</p>

<style>
  .surface {
    position: relative;
    overflow: hidden;
    width: 100%;
    max-height: 260px;
    background: #000;
    border: 1px solid var(--line-2);
    border-radius: var(--radius-row);
  }

  .picture {
    position: absolute;
    display: grid;
    place-items: center;
    overflow: hidden;
    background: color-mix(in srgb, var(--accent) 24%, transparent);
    outline: 1px solid var(--accent);
    outline-offset: -1px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
