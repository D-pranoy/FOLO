<!-- Pairing a Hue bridge, one decision per screen (docs/integrations/hue.md#screens). -->
<script lang="ts">
  import { discover } from "../../devices/providers";
  import type { Session } from "../../stores/session";
  import Wizard from "../Wizard.svelte";
  import BridgeUse from "./BridgeUse.svelte";
  import {
    bridgeId,
    bridgesFound,
    createPairing,
    grouped,
    idPage,
    IDLE,
    instanceOf,
    useBridge,
    type Bridge,
    type PairingState,
  } from "./pairing";

  interface Props {
    session: Session;
    /** The instance to pair, when it is already added. */
    instance?: string;
    /** A bridge found or typed elsewhere; without its id, the first screen asks for it. */
    bridge?: Bridge;
    onclose: () => void;
  }

  let { session, instance = "", bridge, onclose }: Props = $props();

  // svelte-ignore state_referenced_locally
  const documents = session.providers;
  const providers = $derived($documents.doc?.providers ?? []);

  // svelte-ignore state_referenced_locally
  let id = $state(instance);
  // svelte-ignore state_referenced_locally
  let typed = $state({ address: bridge?.address ?? "", id: bridge?.id ?? "" });
  let found = $state.raw<readonly Bridge[] | null>(null);
  let busy = $state<"" | "search" | "add">("");
  let error = $state("");
  let taken = $state(false);
  let pairing = $state.raw<PairingState>(IDLE);
  // svelte-ignore state_referenced_locally
  const pair = createPairing(session.client, (next) => (pairing = next));
  $effect(() => () => pair.stop());

  const typedId = $derived(bridgeId(typed.id));
  const page = $derived(idPage(typed.address));
  const name = $derived(providers.find((p) => p.id === id)?.name ?? "the bridge");
  const step = $derived(!id ? 1 : pairing.phase === "paired" ? 3 : 2);

  async function attempt(what: "search" | "add", action: () => Promise<void>): Promise<void> {
    if (busy) return;
    busy = what;
    error = "";
    try {
      await action();
    } catch (cause) {
      error = cause instanceof Error ? cause.message : String(cause);
    }
    busy = "";
  }

  const search = () => attempt("search", async () => void (found = bridgesFound(await discover(session.client))));

  const choose = (chosen: Bridge) =>
    attempt("add", async () => {
      id = await session.run((client) => useBridge(client, providers, chosen));
    });

  // One picked from the Devices page's own search needs no first screen
  // svelte-ignore state_referenced_locally
  if (!instance && bridge && bridgeId(bridge.id)) void choose(bridge);

  function chooseAnother(): void {
    pair.stop();
    pairing = IDLE;
    id = "";
  }

  const title = $derived.by(() => {
    if (step === 1) return "Find your Hue bridge";
    if (step === 3) return taken ? "In use by another app" : "Your bridge is paired";
    return pairing.phase === "certificate" ? "Is this your bridge?" : "Press the button on the bridge";
  });

  const primary = $derived.by(() => {
    if (step === 1) {
      return { label: busy === "search" ? "Searching…" : "Search the network", onclick: search, disabled: !!busy };
    }
    if (step === 3) return { label: taken ? "Leave it and finish" : "Finish", onclick: onclose };
    switch (pairing.phase) {
      case "idle":
        return { label: "Start", onclick: () => void pair.start(id) };
      case "certificate":
        return { label: "Yes, pair with it", onclick: () => void pair.confirm(id, pairing.fingerprint) };
      case "timeout":
      case "failed":
        return { label: "Try again", onclick: () => void pair.start(id) };
      default:
        return undefined;
    }
  });
</script>

<Wizard
  {title}
  {step}
  steps={3}
  {...primary ? { primary } : {}}
  {...step === 2 ? { onback: chooseAnother } : {}}
  {...step < 3 ? { onskip: onclose, skip: "Not now" } : {}}
>
  {#if step === 1}
    {#if found && !found.length}
      <p>No bridge answered. Check that it is on and on this network, or type its address.</p>
    {/if}
    {#each found ?? [] as each (each.id)}
      <button type="button" class="btn choice" disabled={!!busy} onclick={() => void choose(each)}>
        {each.name}
        <span class="note">{each.address}{instanceOf(providers, each) ? " · already added" : ""}</span>
      </button>
    {/each}
    <form
      onsubmit={(event) => {
        event.preventDefault();
        if (typedId) void choose({ id: typedId, name: bridge?.name ?? "", address: typed.address.trim() });
      }}
    >
      <p>Or type it:</p>
      <label>Address <input maxlength="255" autocomplete="off" bind:value={typed.address} /></label>
      <label>Bridge id <input maxlength="32" autocomplete="off" bind:value={typed.id} /></label>
      <p class="note">
        The id has 16 letters and digits.
        {#if page}
          <a href={page} target="_blank" rel="noreferrer noopener">The bridge's own page</a> shows it as “bridgeid”.
        {:else}
          Once the address is typed, a link here opens the page that shows it.
        {/if}
      </p>
      <button type="submit" class="btn" disabled={!typed.address.trim() || !typedId || !!busy}>Use this bridge</button>
    </form>
  {:else if step === 3}
    {#if !taken}<p>Next, add its lights to a zone in Zones.</p>{/if}
    <BridgeUse client={session.client} {id} fresh onuse={(now) => (taken = now)} />
  {:else if pairing.phase === "idle"}
    <p>Pairing lets FOLO control the lights of {name}. Stay near it: once you start, you have 30 seconds.</p>
  {:else if pairing.phase === "asking"}
    <p role="status">{pairing.message || "Asking the bridge…"}</p>
  {:else if pairing.phase === "button"}
    <p role="status">Press the round button on {name} now.</p>
    <p class="left" role="timer">{pairing.seconds} s left</p>
  {:else if pairing.phase === "certificate"}
    <p>
      Signify didn't sign this bridge's certificate. That is normal for older bridges and for software that acts as one,
      but another device could also be pretending to be your bridge.
    </p>
    <p>Its fingerprint (SHA-256):</p>
    <code>{grouped(pairing.fingerprint)}</code>
    <p>FOLO remembers it and trusts only this certificate from now on.</p>
  {:else if pairing.phase === "timeout"}
    <p role="alert">The button wasn't pressed in time.</p>
  {:else}
    <p class="error" role="alert">{pairing.message}</p>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
</Wizard>

<style>
  form {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    width: 100%;
  }

  input {
    min-height: 40px;
    padding: 4px 8px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  @media (pointer: coarse) {
    input {
      min-height: 48px;
    }
  }

  .choice {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 48px;
  }

  .left {
    font-size: 28px;
    font-variant-numeric: tabular-nums;
  }

  code {
    padding: 10px;
    background: var(--well);
    border-radius: var(--radius-control);
    overflow-wrap: anywhere;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .error {
    color: var(--err-text);
  }
</style>
