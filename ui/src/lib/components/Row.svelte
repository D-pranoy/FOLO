<!-- Level 2: a row, tile or list item of light glass. With onclick it is a button. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    selected?: boolean;
    /** The colour of the selected ring: the item's own, or the accent. */
    accent?: string;
    onclick?: () => void;
    children: Snippet;
  }

  let { selected = false, accent, onclick, children }: Props = $props();
</script>

{#if onclick}
  <button type="button" class={["row", "action", { selected }]} style:--seg={accent} aria-pressed={selected} {onclick}>
    {@render children()}
  </button>
{:else}
  <div class={["row", { selected }]} style:--seg={accent}>
    {@render children()}
  </div>
{/if}

<style>
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    width: 100%;
    min-height: 48px;
    padding: 8px 10px;
    background: var(--panel-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-row);
    color: inherit;
    font: inherit;
    text-align: left;
  }

  .action {
    cursor: pointer;
  }

  .action:hover,
  .action:active {
    background: var(--hover);
    border-color: var(--line-2);
  }

  .selected {
    box-shadow: inset 0 0 0 1px var(--seg, var(--accent));
  }
</style>
