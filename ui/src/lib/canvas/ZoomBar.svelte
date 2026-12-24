<!-- Zoom without a gesture: the buttons under a canvas that pinches. -->
<script lang="ts">
  interface Props {
    /** What is zoomed, for screen readers. */
    label: string;
    zoom: number;
    max: number;
    /** By this factor, on what is selected. */
    onzoom: (factor: number) => void;
    onfit: () => void;
  }

  let { label, zoom, max, onzoom, onfit }: Props = $props();
</script>

<div role="group" aria-label={`Zoom ${label}`}>
  <button type="button" class="btn" aria-label="Zoom out" disabled={zoom <= 1} onclick={() => onzoom(1 / 2)}>−</button>
  <button type="button" class="btn" aria-label="Zoom in" disabled={zoom >= max} onclick={() => onzoom(2)}>+</button>
  <button type="button" class="btn" disabled={zoom <= 1} onclick={onfit}>Fit</button>
  <span class="mono">{zoom.toFixed(1)}×</span>
</div>

<style>
  div {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-top: 8px;
  }

  span {
    margin-left: 4px;
    color: var(--muted);
    font-size: 12px;
  }
</style>
