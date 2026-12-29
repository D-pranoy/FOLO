<!-- Pairing a Hue bridge, one decision per screen (docs/integrations/hue.md#screens). -->
<script lang="ts">
  import { holdFocus } from "../../a11y/focus";
  import { addressOf, discover } from "../../devices/providers";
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
    PROOF,
    proves,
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
    /** What leaving it unfinished is called. */
    leave?: string;
    /** Its instance is known now, or not any more (empty). */
    onchosen?: (instance: string) => void;
    /** `finished` is false when it was left for later. */
    onclose: (finished: boolean) => void;
  }

  let { session, instance = "", bridge, leave = "Not now", onchosen, onclose }: Props = $props();

  // svelte-ignore state_referenced_locally
  const documents = session.providers;
  const providers = $derived($documents.doc?.providers ?? []);

  // One added without the bridge's id can't be paired: its address is asked for the id first
  // svelte-ignore state_referenced_locally
  const bare = providers.find((p) => p.id === instance && p.settings.kind === "hue" && !p.settings.bridge_id);
  // svelte-ignore state_referenced_locally
  let id = $state(bare ? "" : instance);
  // svelte-ignore state_referenced_locally
  let address = $state(bridge?.address ?? (bare ? addressOf(bare) : ""));
  let typed = $state("");
  /** The certificate the person accepted here. The node keeps it only when pairing succeeds. */
  let accepted = $state("");
  /** Where the bridge was found, when FOLO has it elsewhere: the node stores it after pairing. */
  let moved = $state("");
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
  const added = $derived(providers.find((p) => p.id === id));
  const name = $derived(added?.name ?? "the bridge");
  const where = $derived(moved || (added ? addressOf(added) : ""));
  const addedId = $derived(added?.settings.kind === "hue" ? added.settings.bridge_id : "");
  const step = $derived(!id ? 1 : pairing.phase === "paired" ? 3 : 2);

  async function attempt(what: "search" | "ask" | "add", action: () => Promise<void>): Promise<void> {
    if (busy) return;
    const rescue = holdFocus();
    busy = what;
    error = "";
    try {
      await action();
    } catch (cause) {
      error = cause instanceof Error ? cause.message : String(cause);
    }
    busy = "";
    void rescue();
  }

  const search = () => attempt("search", async () => void (found = bridgesFound(await discover(session.client))));

  const choose = (chosen: Bridge) =>
    attempt("add", async () => {
      const used = await session.run((client) => useBridge(client, providers, chosen));
      moved = used.address;
      id = used.id;
      onchosen?.(id);
    });

  // What a typed address says of itself is for the person to confirm
  const ask = () => attempt("ask", async () => void (claim = await probe(session.client, address)));

  // One from the Devices page needs no first screen: found there, or typed there
  // svelte-ignore state_referenced_locally
  if (!id && address) void (bridge?.id ? choose(bridge) : ask());

  const start = (): void => void (accepted ? pair.confirm(id, accepted, moved) : pair.start(id, moved));

  function chooseAnother(): void {
    pair.stop();
    pairing = IDLE;
    claim = null;
    typed = "";
    accepted = "";
    moved = "";
    id = "";
    onchosen?.("");
  }

  const title = $derived.by(() => {
    if (step === 1) return claim ? "Is this your bridge?" : "Find your Hue bridge";
    if (step === 3) return taken ? "In use by another app" : "Your bridge is paired";
    if (pairing.phase !== "certificate") return "Press the button on the bridge";
    return pairing.changed ? "This bridge's certificate has changed" : "Trust its certificate?";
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
    if (step === 3) return { label: taken ? "Leave it and finish" : "Finish", onclick: () => onclose(true) };
    switch (pairing.phase) {
      case "idle":
        return { label: "Start", onclick: start };
      case "certificate":
        // It stands where Start was: a second tap there may only do the safe thing
        return { label: "Don't pair", onclick: chooseAnother };
      case "timeout":
      case "failed":
        return { label: "Try again", onclick: start };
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
  {...step < 3 ? { onskip: () => onclose(false), skip: leave } : {}}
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
        FOLO has this bridge as {known.name}, at {known.settings.address}. It keeps that address until pairing at the
        new one has worked.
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
    {#if added?.enabled === false}
      <p>It is switched off in FOLO. Turn on “Use it” on the Devices page to use its lights.</p>
    {:else}
      <BridgeUse client={session.client} {id} fresh onuse={(now) => (taken = now)} />
    {/if}
  {:else if pairing.phase === "idle"}
    <p>Pairing lets FOLO control the lights of {name}. Stay near it: once you start, you have 30 seconds.</p>
    {#if moved}
      <p>
        FOLO has it at {added ? addressOf(added) : ""} and changes that to {moved} only once pairing there has worked.
      </p>
    {/if}
  {:else if pairing.phase === "asking"}
    <p role="status">{pairing.message || "Asking the bridge…"}</p>
  {:else if pairing.phase === "button"}
    <p role="status">Press the round button on {name} now.</p>
    <p class="left" role="timer">{pairing.seconds} s left</p>
  {:else if pairing.phase === "certificate"}
    {#if pairing.changed}
      <p class="error" role="alert">
        FOLO trusted {name} with another certificate before, and now something at its address shows a new one. This is what
        you would see if another device pretended to be your bridge. Pair only if you know why it changed, for example because
        you reset or replaced the bridge.
      </p>
    {:else}
      <p>
        Signify didn't sign the certificate of {name}. Older bridges and software that acts as a bridge are like that,
        but so is another device that pretends to be yours. FOLO trusts only the certificate you accept here.
      </p>
    {/if}
    <dl>
      <dt>Address</dt>
      <dd>{where}</dd>
      <dt>Bridge id</dt>
      <dd><code>{grouped(addedId)}</code></dd>
      <dt>Fingerprint (SHA-256)</dt>
      <dd><code>{grouped(pairing.fingerprint)}</code></dd>
    </dl>
    <p>Check before you go on:</p>
    <ul>
      <li>
        The address has to be your bridge's. The Hue app shows it in the bridge's settings, and your router lists it.
      </li>
      {#if pairing.changed}
        <li>
          Did you reset or replace the bridge, or does another program act as it now? If not, choose “Don't pair”. FOLO
          then keeps the bridge as it was.
        </li>
      {:else}
        <li>
          A bridge that is software shows its fingerprint on the computer it runs on. A browser on another device shows
          the one of https://{where}, but a match there only says that both reach the same device.
        </li>
      {/if}
    </ul>
    <form
      onsubmit={(event) => {
        event.preventDefault();
        if (!proves(typed, pairing.fingerprint)) return;
        typed = "";
        accepted = pairing.fingerprint;
        start();
      }}
    >
      <label>
        {pairing.changed ? "If you know why it changed" : "If it is your bridge"}, type the last {PROOF} characters of the
        fingerprint
        <input maxlength="8" autocomplete="off" autocapitalize="off" spellcheck="false" bind:value={typed} />
      </label>
      <button type="submit" class="btn" disabled={!proves(typed, pairing.fingerprint)}>
        Pair with this certificate
      </button>
    </form>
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

  ul {
    margin: 0;
    padding-left: 18px;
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
