<!--
  On a controller: who it is, for a person at a source who asks to join without
  an invite (ADR-0058 D8). None of this is secret, and none of it replaces the
  code that both screens show.
-->
<script lang="ts">
  import type { components } from "../api/schema";
  import type { Session } from "../stores/session";

  interface Props {
    session: Session;
  }

  let { session }: Props = $props();

  let identity = $state.raw<components["schemas"]["ControllerIdentity"] | null>(null);
  let failed = $state("");

  $effect(() => {
    session.client
      .get("/system/identity")
      .then((answer) => (identity = answer))
      .catch((cause: Error) => (failed = `Couldn't read it: ${cause.message}`));
  });
</script>

{#if identity}
  <p>
    On the source, pick the controller with this fingerprint, not one by its name. Then compare the code on both
    screens: only that is the proof.
  </p>
  <dl>
    <dt>Fingerprint</dt>
    <dd class="mono">{identity.fingerprint}</dd>
    <dt>Name</dt>
    <dd><bdi>{identity.name || "No name"}</bdi></dd>
    <dt>Address</dt>
    {#each identity.addresses as address (address)}
      <dd class="mono">{address}</dd>
    {:else}
      <dd>None: turn on remote access, or allow a name or address for it.</dd>
    {/each}
    <dt>Public key</dt>
    <dd class="mono">{identity.public_key}</dd>
  </dl>
  <p class="note">A source that finds no controllers needs the address and the public key instead.</p>
{/if}
{#if failed}<p class="warning" role="alert">{failed}</p>{/if}

<style>
  dl {
    margin: 0;
  }

  dt,
  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  dd {
    margin: 0 0 8px;
    overflow-wrap: anywhere;
    user-select: text;
  }

  .warning {
    color: var(--warn);
    font-size: 12.5px;
  }
</style>
