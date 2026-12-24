<!-- A card of tools: it folds in place, or on phones opens as a bottom sheet. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  import { phone } from "../layout";
  import Card from "./Card.svelte";
  import Sheet from "./Sheet.svelte";

  interface Props {
    title: string;
    /** The card's key (Card.svelte). */
    key: string;
    children: Snippet;
  }

  let { title, key, children }: Props = $props();
  let open = $state(false);
</script>

{#if phone.current}
  <button type="button" aria-haspopup="dialog" onclick={() => (open = true)}>
    <span>{title}</span>
    <span class="more" aria-hidden="true">›</span>
  </button>
  <Sheet {title} bind:open {children} />
{:else}
  <Card {title} {key} {children} />
{/if}

<style>
  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    min-height: 48px;
    padding: 8px 16px;
    background: var(--panel-3);
    border: 1px solid var(--glass-line);
    border-radius: var(--radius);
    color: var(--text);
    font: inherit;
    font-weight: 650;
    text-align: left;
    cursor: pointer;
  }

  button:hover,
  button:active {
    border-color: var(--line-hover);
  }

  .more {
    color: var(--muted);
    font-size: 18px;
  }
</style>
