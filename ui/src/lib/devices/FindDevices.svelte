<!-- For the wizards: search the network or type an address, and add one device. -->
<script lang="ts">
  import { holdFocus } from "../a11y/focus";
  import type { ProviderInstance } from "../api/types";
  import type { Session } from "../stores/session";
  import { discover, isAdded, KIND_NAMES, newProvider, type Discovered, type Kind } from "./providers";

  interface Props {
    session: Session;
    kinds: readonly Kind[];
    /** With the id of the device's new instance. */
    onadded: (id: string) => void;
    /**
     * Pairs a Hue bridge step by step, once that wizard is there. A typed one
     * has no id yet, which that wizard asks for.
     */
    onpair?: (bridge: { id: string; name: string; address: string }) => void;
  }

  let { session, kinds, onadded, onpair }: Props = $props();

  // svelte-ignore state_referenced_locally
  const documents = session.providers;
  const providers = $derived($documents.doc?.providers ?? []);

  let found = $state.raw<readonly Discovered[] | null>(null);
  let busy = $state<"" | "search" | "add">("");
  let failed = $state("");
  let address = $state("");
  // svelte-ignore state_referenced_locally
  let kind = $state<Kind>(kinds[0] ?? "wled");

  async function attempt(what: "search" | "add", action: () => Promise<void>): Promise<void> {
    const rescue = holdFocus();
    busy = what;
    failed = "";
    try {
      await action();
    } catch (cause) {
      failed = `${what === "search" ? "The search failed" : "Couldn't add it"}: ${(cause as Error).message}`;
    }
    busy = "";
    void rescue();
  }

  const search = (): Promise<void> =>
    attempt("search", async () => {
      found = (await discover(session.client, kinds)).filter((device) => kinds.includes(device.kind));
    });

  const add = (body: Partial<ProviderInstance>): Promise<void> =>
    attempt("add", async () => {
      const made = await session.run((client) => client.post("/providers", { body }));
      address = "";
      onadded(made.id);
    });
</script>

<button type="button" class="btn start" disabled={!!busy} onclick={() => void search()}>
  {busy === "search" ? "Searching…" : found ? "Search again" : "Search the network"}
</button>
<div role="status">
  {#if found && !found.length}
    <p class="note">Nothing answered. Check that it has power and is on this network, or type its address.</p>
  {/if}
</div>
{#each found ?? [] as device (`${device.kind}/${device.id}/${device.address}`)}
  <div class="row">
    <span class="grow">
      {device.name} <span class="note">{kinds.length > 1 ? `${KIND_NAMES[device.kind]} · ` : ""}{device.address}</span>
    </span>
    {#if isAdded(providers, device)}
      <span class="note">Added</span>
    {:else if device.kind === "hue" && onpair}
      <button type="button" class="btn" aria-label={`Pair ${device.name}`} onclick={() => onpair(device)}>Pair</button>
    {:else}
      <button
        type="button"
        class="btn"
        aria-label={`Add ${device.name}`}
        disabled={!!busy}
        onclick={() => void add(newProvider(device.kind, device.name, device.address, device.id))}
      >
        Add
      </button>
    {/if}
  </div>
{/each}

<form
  class="row"
  onsubmit={(event) => {
    event.preventDefault();
    // Added without its id, a bridge could never be paired
    if (kind === "hue" && onpair) onpair({ id: "", name: "", address: address.trim() });
    else void add(newProvider(kind, "", address));
  }}
>
  {#if kinds.length > 1}
    <select aria-label="Kind of device" bind:value={kind}>
      {#each kinds as each (each)}
        <option value={each}>{KIND_NAMES[each]}</option>
      {/each}
    </select>
  {/if}
  <input class="grow" aria-label="Address" placeholder="Or its address" maxlength="255" bind:value={address} />
  <button type="submit" class="btn" disabled={!address.trim() || !!busy}>
    {kind === "hue" && onpair ? "Pair" : "Add"}
  </button>
</form>
{#if failed}<p class="error" role="alert">{failed}</p>{/if}

<style>
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    min-height: 48px;
  }

  .grow {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .start {
    align-self: flex-start;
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

  .error {
    color: var(--err-text);
  }
</style>
