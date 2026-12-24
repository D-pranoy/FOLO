<!-- Pairing a Hue bridge, one decision per screen (docs/integrations/hue.md#screens). -->
<script lang="ts">
  import { discover } from "../../devices/providers";
  import type { Session } from "../../stores/session";
  import Wizard from "../Wizard.svelte";
  import BridgeUse from "./BridgeUse.svelte";
  import {
    bridgesFound,
    createPairing,
    grouped,
    IDLE,
    instanceOf,
    probe,
    useBridge,
    type Bridge,
    type Claim,
    type PairingState,
  } from "./pairing";

  interface Props {
    session: Session;
    /** The instance to pair, when it is already added. */
    instance?: string;
    /** A bridge found or typed elsewhere; without its id, the address is asked for it. */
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
  let address = $state(bridge?.address ?? "");
  let claim = $state.raw<Claim | null>(null);
  let found = $state.raw<readonly Bridge[] | null>(null);
  let busy = $state<"" | "search" | "ask" | "add">("");
  let error = $state("");
  let taken = $state(false);
  let pairing = $state.raw<PairingState>(IDLE);
  // svelte-ignore state_referenced_locally
  const pair = createPairing(session.client, (next) => (pairing = next));
  $effect(() => () => pair.stop());

  /** The instance the typed address's bridge already has. */
  const known = $derived(claim ? instanceOf(providers, { ...claim, id: claim.bridge_id }) : undefined);
  const name = $derived(providers.find((p) => p.id === id)?.name ?? "the bridge");
  const step = $derived(!id ? 1 : pairing.phase === "paired" ? 3 : 2);

  async function attempt(what: "search" | "ask" | "add", action: () => Promise<void>): Promise<void> {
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

  // What a typed address says of itself is for the person to confirm
  const ask = () => attempt("ask", async () => void (claim = await probe(session.client, address)));

  // One from the Devices page needs no first screen: found there, or typed there
  // svelte-ignore state_referenced_locally
  if (!instance && bridge) void (bridge.id ? choose(bridge) : ask());

  function chooseAnother(): void {
    pair.stop();
    pairing = IDLE;
    claim = null;
    id = "";
  }

  const title = $derived.by(() => {
    if (step === 1) return claim ? "Is this your bridge?" : "Find your Hue bridge";
    if (step === 3) return taken ? "In use by another app" : "Your bridge is paired";
    return pairing.phase === "certificate" ? "Trust its certificate?" : "Press the button on the bridge";
  });

  const primary = $derived.by(() => {
    if (step === 1) {
      if (claim) {
        const { bridge_id, name: called, address: at } = claim;
        const chosen = { id: bridge_id, name: bridge?.name || called, address: at };
        return { label: "Yes, use this bridge", onclick: () => void choose(chosen), disabled: !!busy };
      }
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
  {...step === 2 || (step === 1 && claim) ? { onback: chooseAnother } : {}}
  {...step < 3 ? { onskip: onclose, skip: "Not now" } : {}}
>
  {#if step === 1 && claim}
    <p>This is what the device at {claim.address} says of itself. Go on only if it is your bridge.</p>
    <dl>
      <dt>Name</dt>
      <dd>{claim.name}</dd>
      <dt>Bridge id</dt>
      <dd><code>{grouped(claim.bridge_id)}</code></dd>
      <dt>Model</dt>
      <dd>{claim.model}</dd>
    </dl>
    {#if !claim.signed}
      <p class="warn">Signify didn't sign its certificate, so FOLO asks you about that next.</p>
    {/if}
    {#if known?.settings.kind === "hue" && known.settings.address !== claim.address}
      <p class="warn">
        FOLO has this bridge as {known.name}, at {known.settings.address}. It will use the new address.
      </p>
    {/if}
  {:else if step === 1}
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
        void ask();
      }}
    >
      <label>Or type its address <input maxlength="255" autocomplete="off" bind:value={address} /></label>
      <button type="submit" class="btn" disabled={!address.trim() || !!busy}>
        {busy === "ask" ? "Asking…" : "Ask this address"}
      </button>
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

  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    align-items: center;
    gap: 6px 14px;
    margin: 0;
  }

  dt {
    color: var(--muted);
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .warn {
    color: var(--warn);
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
