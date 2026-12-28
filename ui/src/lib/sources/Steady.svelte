<!-- A row that never gets lower, so what is below it stays in place when its content shrinks. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    /** Also takes the focus of a button in it that goes. */
    id: string;
    /** What it is, for screen readers. */
    label: string;
    children: Snippet;
  }

  let { id, label, children }: Props = $props();

  // In fractions of a pixel: `offsetHeight` is rounded, and would let the row shrink by the rest
  let size = $state<ResizeObserverSize[]>();
  let greatest = $state(0);
  $effect(() => {
    const height = size?.[0]?.blockSize ?? 0;
    if (height > greatest) greatest = height;
  });
</script>

<div
  {id}
  class="steady"
  role="group"
  tabindex="-1"
  aria-label={label}
  bind:borderBoxSize={size}
  style:min-height={`${greatest}px`}
>
  {@render children()}
</div>

<style>
  .steady {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
    padding: 10px;
    background: var(--panel-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-row);
  }
</style>
