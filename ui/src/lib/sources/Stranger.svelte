<!--
  Another computer's own words, before it is paired. They stand in a line of
  their own that says whose they are, small and boxed, away from the code; the
  fingerprint, which is made from its key, is Fingerprint.svelte's.
-->
<script lang="ts">
  import { systemOf, words } from "./words";

  interface Props {
    name: string;
    platform?: string;
  }

  let { name, platform = "" }: Props = $props();
  const said = $derived(words(name));
  const system = $derived(systemOf(platform));
</script>

<p class="stranger">
  {#if said}It calls itself <q><bdi>{said}</bdi></q>{:else}It gives no usable name{/if}{#if system}, on {system}{/if}.
</p>

<style>
  .stranger {
    max-width: 100%;
    padding: 2px 8px;
    overflow: hidden;
    border-left: 2px solid var(--line-2);
    color: var(--muted);
    font-size: 12.5px;
    font-style: italic;
    line-height: 1.7;
    overflow-wrap: anywhere;
  }
</style>
