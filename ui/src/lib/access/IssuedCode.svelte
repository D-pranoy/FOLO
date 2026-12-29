<!--
  The connect code of a device that was just added, shown this once. The key is
  live from the moment it is made, so nothing but the person may take it away.
-->
<script lang="ts">
  import CodeCard from "../codes/CodeCard.svelte";
  import Panel from "../components/Panel.svelte";
  import { scopeName } from "./access";
  import { pagesOf, type IssuedClient } from "./clients";

  interface Props {
    issued: IssuedClient;
    onhide: () => void;
  }

  let { issued, onhide }: Props = $props();
  const pages = $derived(pagesOf(issued.connect_code));

  let heading = $state<HTMLElement>();
  // The button that made it is further down
  $effect(() => heading?.scrollIntoView({ block: "nearest" }));
</script>

<Panel>
  <h2 bind:this={heading}>Connect <bdi>{issued.client.name}</bdi></h2>
  <p class="note">This code is shown only now. {scopeName(issued.client.scope)}.</p>
  <CodeCard label="Connect code" code={issued.connect_code} />
  {#if pages.length}
    <p class="note">In a browser, open one of these on the device and paste the link to sign in:</p>
    <ul class="mono">
      {#each pages as page (page)}<li>{page}</li>{/each}
    </ul>
  {:else}
    <p class="warning">
      This code names this computer only, so it works on no other device. Turn on remote access, restart FOLO, then add
      the device again.
    </p>
  {/if}
  <button type="button" class="btn" onclick={onhide}>Done, hide the code</button>
</Panel>

<style>
  h2 {
    font-size: 14px;
    font-weight: 650;
  }

  ul {
    margin: 0;
    padding-left: 18px;
    font-size: 12.5px;
    overflow-wrap: anywhere;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warning {
    color: var(--warn);
    font-size: 12.5px;
  }

  button {
    align-self: flex-start;
  }
</style>
