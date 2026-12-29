<!--
  The start of the open page: where focus goes when another section opens, and
  where the skip link leads. It also names the document after the section. While
  something else has the page there is none, and the wizard's title is the start.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import { pageStart } from "../a11y/focus";

  interface Props {
    /** The section, or what has the page to itself. */
    name: string;
    /** Something else, the first run or a task, has the page to itself and takes the focus. */
    away?: boolean;
  }

  let { name, away = false }: Props = $props();

  // Loading the page isn't opening another section
  let was = untrack(() => ({ name, away }));
  $effect(() => {
    const now = { name, away };
    if (!now.away && (now.name !== was.name || was.away)) pageStart()?.focus();
    was = now;
  });
</script>

<svelte:head><title>{`${name} · FOLO`}</title></svelte:head>

{#if !away}<p data-page-start tabindex="-1">{name} page</p>{/if}

<style>
  p {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
