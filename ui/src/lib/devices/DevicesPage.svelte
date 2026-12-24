<!-- Providers: what drives the lights, discovery and basic administration (RB-11 step 8). -->
<script lang="ts">
  import type { ProviderInstance } from "../api/types";
  import Panel from "../components/Panel.svelte";
  import Pill from "../components/Pill.svelte";
  import Switch from "../components/Switch.svelte";
  import type { Session } from "../stores/session";
  import { toast, undoToast } from "../stores/toasts";
  import BridgeUse from "../wizards/hue/BridgeUse.svelte";
  import HueWizard from "../wizards/hue/HueWizard.svelte";
  import type { Bridge } from "../wizards/hue/pairing";
  import ConfirmChange from "./ConfirmChange.svelte";
  import HyperionAdmin from "./HyperionAdmin.svelte";
  import {
    addressOf,
    discover,
    isAdded,
    KIND_NAMES,
    newProvider,
    stateOf,
    type Discovered,
    type Kind,
  } from "./providers";
  import WledAdmin from "./WledAdmin.svelte";

  let { session }: { session: Session } = $props();

  // svelte-ignore state_referenced_locally
  const documents = session.providers;
  // svelte-ignore state_referenced_locally
  const live = session.live;

  const providers = $derived($documents.doc?.providers ?? []);
  let found = $state.raw<readonly Discovered[] | null>(null);
  let searching = $state(false);
  let open = $state("");
  let removing = $state<ProviderInstance | null>(null);
  let manual = $state<{ kind: Kind; name: string; address: string }>({ kind: "wled", name: "", address: "" });

  /** The Hue bridge being paired: an instance, one just found, or neither yet. */
  let hue = $state.raw<{ instance?: string; bridge?: Bridge } | null>(null);

  const failed = (what: string, cause: unknown): void => toast(`${what}: ${(cause as Error).message}`);

  async function search(): Promise<void> {
    searching = true;
    try {
      found = await discover(session.client);
    } catch (cause) {
      failed("Discovery failed", cause);
    }
    searching = false;
  }

  async function add(body: Partial<ProviderInstance>): Promise<boolean> {
    try {
      await session.run((client) => client.post("/providers", { body }));
      return true;
    } catch (cause) {
      failed("Couldn't add it", cause);
      return false;
    }
  }

  async function remove(provider: ProviderInstance): Promise<void> {
    removing = null;
    const copy = structuredClone($state.snapshot(provider)) as ProviderInstance;
    try {
      await session.run((client) => client.delete("/providers/{id}", { path: { id: copy.id } }));
    } catch (cause) {
      failed("Couldn't remove it", cause);
      return;
    }
    undoToast(`Removed ${copy.name}`, () => void add(copy));
  }

  const setEnabled = (id: string, enabled: boolean): void =>
    documents.edit(id, (doc) => {
      const target = doc.providers.find((p) => p.id === id);
      if (target) target.enabled = enabled;
    });
</script>

<div class="page">
  {#if hue}
    {#key hue}
      <HueWizard {session} {...hue} onclose={() => (hue = null)} />
    {/key}
  {/if}

  {#if !providers.length}
    <Panel title="Nothing added yet"><p>Search the network, or add a device by its address.</p></Panel>
  {/if}

  {#each providers as provider (provider.id)}
    {const state = $derived(stateOf(provider, $live.status))}
    <Panel title={provider.name}>
      <div class="row">
        <span class="note">{KIND_NAMES[provider.kind]} · {addressOf(provider) || "no address"}</span>
        <Pill label={provider.kind === "hue" && state.pill === "err" ? "Error" : state.label} status={state.pill} />
        <Switch label="Use it" checked={provider.enabled} onchange={(on) => setEnabled(provider.id, on)} />
      </div>
      {#if provider.kind === "hue" && state.pill === "err"}
        <!-- It may say what to do, which a pill has no room for -->
        <p role="status">{state.label}</p>
      {/if}
      <div class="row">
        {#if provider.kind === "hue"}
          <button type="button" class="btn" onclick={() => (hue = { instance: provider.id })}>
            {state.pill === "ok" ? "Pair again" : "Pair"}
          </button>
        {/if}
        {#if provider.enabled}
          <button
            type="button"
            class="btn"
            aria-expanded={open === provider.id}
            onclick={() => (open = open === provider.id ? "" : provider.id)}
          >
            {provider.kind === "hue" ? "Who uses it" : "Settings on the device"}
          </button>
        {/if}
        <button type="button" class="btn danger" onclick={() => (removing = provider)}>Remove</button>
      </div>
      {#if removing?.id === provider.id}
        <ConfirmChange
          summary={provider.kind === "hue"
            ? `Remove ${provider.name}? FOLO forgets its pairing, so adding it again needs the bridge's button.`
            : `Remove ${provider.name}? FOLO forgets its saved PIN or token. The device itself isn't changed.`}
          confirm="Remove"
          onconfirm={() => void remove(provider)}
          oncancel={() => (removing = null)}
        />
      {/if}
      {#if open === provider.id && provider.enabled}
        {#if provider.kind === "wled"}
          <WledAdmin client={session.client} id={provider.id} />
        {:else if provider.kind === "hyperion"}
          <HyperionAdmin client={session.client} id={provider.id} />
        {:else}
          <BridgeUse client={session.client} id={provider.id} />
        {/if}
      {/if}
    </Panel>
  {/each}

  <Panel title="Search">
    <div class="row">
      <button type="button" class="btn" disabled={searching} onclick={() => void search()}>
        {searching ? "Searching…" : "Search the network"}
      </button>
      <button type="button" class="btn" onclick={() => (hue = {})}>Pair a Hue bridge</button>
    </div>
    {#if found && !found.length}<p class="note">Nothing answered.</p>{/if}
    {#each found ?? [] as device (`${device.kind}/${device.id}/${device.address}`)}
      <div class="row">
        <span>{device.name} · {KIND_NAMES[device.kind]} · {device.address}</span>
        {#if isAdded(providers, device)}
          <span class="note">Added</span>
        {:else}
          <button
            type="button"
            class="btn"
            onclick={() => {
              if (device.kind === "hue") hue = { bridge: device };
              else void add(newProvider(device.kind, device.name, device.address, device.id));
            }}
          >
            {device.kind === "hue" ? "Pair" : "Add"}
          </button>
        {/if}
      </div>
    {/each}
  </Panel>

  <Panel title="Add by address">
    <form
      class="row"
      onsubmit={(event) => {
        event.preventDefault();
        if (manual.kind === "hue") {
          hue = { bridge: { id: "", name: manual.name, address: manual.address } };
          return;
        }
        void add(newProvider(manual.kind, manual.name, manual.address)).then((added) => {
          if (added) manual = { ...manual, name: "", address: "" };
        });
      }}
    >
      <select aria-label="Kind of device" bind:value={manual.kind}>
        {#each Object.entries(KIND_NAMES) as [kind, name] (kind)}
          <option value={kind}>{name}</option>
        {/each}
      </select>
      <input aria-label="Name" placeholder="Name" maxlength="64" bind:value={manual.name} />
      <input aria-label="Address" placeholder="Address" maxlength="255" bind:value={manual.address} />
      <button type="submit" class="btn" disabled={!manual.address.trim()}>Add</button>
    </form>
  </Panel>
</div>

<style>
  .page {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }

  input,
  select {
    min-height: 40px;
    padding: 4px 8px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  @media (pointer: coarse) {
    input,
    select {
      min-height: 48px;
    }
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
