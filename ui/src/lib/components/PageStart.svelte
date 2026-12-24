<!--
  The start of the open page: where focus goes when another section opens, and
  where the skip link leads. It also names the document after the section.
-->
<script lang="ts">
  import { untrack } from "svelte";

  import { PAGE_START } from "../a11y/focus";

  interface Props {
    name: string;
    /** Something else, such as the first run, has the page to itself. */
    away?: boolean;
  }

  let { name, away = false }: Props = $props();

  let element: HTMLElement;
  // Loading the page isn't opening another section
  let was = untrack(() => ({ name, away }));
  $effect(() => {
    const now = { name, away };
    if (!now.away && (now.name !== was.name || was.away)) element.focus();
    was = now;
  });
</script>

<svelte:head><title>{away ? "FOLO" : `${name} · FOLO`}</title></svelte:head>

<p id={PAGE_START} bind:this={element} tabindex="-1">{name} page</p>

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
