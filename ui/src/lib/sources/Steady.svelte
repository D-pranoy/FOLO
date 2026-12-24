<!-- A row that never gets lower, so what is below it stays in place when its content shrinks. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    /** What it is, for screen readers. */
    label: string;
    children: Snippet;
  }

  let { label, children }: Props = $props();

  let height = $state(0);
  let greatest = $state(0);
  $effect(() => {
    if (height > greatest) greatest = height;
  });
</script>

<div class="steady" role="group" aria-label={label} bind:offsetHeight={height} style:min-height={`${greatest}px`}>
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
