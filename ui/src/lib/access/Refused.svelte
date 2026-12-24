<!--
  The edits that were refused because the key has everyday access only. They
  were taken back and are never sent again, so this is where they are told of.
-->
<script lang="ts">
  import type { Session } from "../stores/session";
  import { refusalText } from "./access";

  interface Props {
    session: Session;
  }

  let { session }: Props = $props();
  // svelte-ignore state_referenced_locally
  const refusals = session.refusals;
</script>

{#if $refusals.length}
  <div class="refused" role="alert">
    <p>These changes need admin access, so they weren't saved and were taken back:</p>
    <ul>
      {#each $refusals as refusal (`${refusal.document} ${refusal.id}`)}
        <li>{refusalText(refusal)}</li>
      {/each}
    </ul>
    <p>They won't be sent later. To make them, sign in with an admin key and change this again.</p>
    <button type="button" class="btn" onclick={() => session.dismissRefusals()}>Dismiss</button>
  </div>
{/if}

<style>
  .refused {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 14px;
    background: var(--panel-2);
    border: 1px solid var(--warn);
    border-radius: var(--radius-row);
    font-size: 13px;
  }

  ul {
    margin: 0;
    padding-left: 18px;
    overflow-wrap: anywhere;
  }

  button {
    align-self: flex-start;
  }
</style>
