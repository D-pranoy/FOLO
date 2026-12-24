<!--
  External ingest tokens: programs outside FOLO that send frames. A token works
  like a password, so it is only held here, and goes when it is hidden or revoked.
-->
<script lang="ts">
  import type { components } from "../api/schema";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import Row from "../components/Row.svelte";
  import type { Session } from "../stores/session";
  import { toast } from "../stores/toasts";
  import { askable, choices, drawsOn, endpoint, lastUsed, type IngestToken } from "./ingest";
  import { rankedSurfaces } from "./sources";

  interface Props {
    session: Session;
    /** On a source: programs on this computer only, for whatever its controller assigns. */
    local: boolean;
    /** The tokens as last read, for the priority lists. */
    tokens: readonly IngestToken[];
  }

  let { session, local, tokens = $bindable() }: Props = $props();

  // svelte-ignore state_referenced_locally
  const zones = session.zones;
  const surfaces = $derived(rankedSurfaces($zones.doc?.zones ?? []));

  let name = $state("");
  let chosen = $state<string[]>([]);
  let issued = $state.raw<components["schemas"]["IssuedIngestToken"] | null>(null);
  let failed = $state("");
  let unread = $state("");
  let busy = $state(false);
  let told = $state("");
  let field = $state<HTMLTextAreaElement>();
  let asked = 0;

  async function read(): Promise<void> {
    const mine = ++asked;
    try {
      const answer = await session.client.get("/ingest/tokens");
      if (mine !== asked) return;
      tokens = answer;
      unread = "";
    } catch (cause) {
      if (mine === asked) unread = (cause as Error).message;
    }
  }

  $effect(() => void read());

  async function create(): Promise<void> {
    busy = true;
    failed = "";
    told = "";
    try {
      const body = local ? { name: name.trim() } : { name: name.trim(), surfaces: [...chosen] };
      issued = await session.client.post("/ingest/tokens", { body });
      name = "";
      chosen = [];
    } catch (cause) {
      issued = null;
      failed = (cause as Error).message;
    } finally {
      busy = false;
    }
    await read();
  }

  async function revoke(id: string): Promise<void> {
    try {
      await session.client.delete("/ingest/tokens/{id}", { path: { id } });
      if (issued?.info.id === id) issued = null;
    } catch (cause) {
      toast(`Couldn't revoke the token: ${(cause as Error).message}`);
    }
    await read();
  }

  async function copy(token: string): Promise<void> {
    try {
      // Only secure pages have the clipboard; a controller on the LAN is plain HTTP
      await navigator.clipboard.writeText(token);
      told = "Copied";
    } catch {
      field?.select();
      told = "Selected: copy it with your keyboard or the menu";
    }
  }
</script>

<p class="note">
  {#if local}
    A program on this computer can send its own frames for the surfaces your controller assigned here. They replace this
    computer's effects while they arrive.
  {:else}
    A program outside FOLO, such as a game or a script, can draw on the surfaces you choose. It starts last in their
    priority, and you can move it up there.
  {/if}
</p>

{#each tokens as token (token.id)}
  <Row>
    <span class="grow">
      <span>{token.name}</span>
      <span class="note">{drawsOn(token, surfaces)}</span>
      <span class="note">{lastUsed(token)}</span>
    </span>
    <ConfirmButton
      label="Revoke"
      confirm="Revoke it?"
      about={token.name}
      onconfirm={() => void revoke(token.id)}
    />
  </Row>
{/each}
{#if unread}<p class="note" role="alert">Couldn't list the tokens: {unread}</p>{/if}

<label class="note">
  Program's name
  <input type="text" maxlength="64" autocomplete="off" bind:value={name} />
</label>
{#if !local}
  <fieldset>
    <legend class="note">Surfaces it may draw on</legend>
    {#each choices(surfaces) as surface (surface.id)}
      <label class="choice">
        <input type="checkbox" value={surface.id} bind:group={chosen} />
        {surface.title}
      </label>
    {:else}
      <p class="note">There is no zone yet.</p>
    {/each}
  </fieldset>
{/if}
<button type="button" class="btn" disabled={busy || !askable(name, chosen, local)} onclick={() => void create()}>
  Create token
</button>

{#if issued}
  {@const token = issued.token}
  <p class="note">
    The token for {issued.info.name}. It is shown only now. Treat it like a password.
  </p>
  <textarea bind:this={field} class="mono" aria-label="Ingest token" readonly rows="2" value={token}></textarea>
  <p class="note">
    Connect to <span class="mono">{endpoint(window.location, local)}</span> and send the token in the header
    <span class="mono">Authorization: Bearer</span>.
  </p>
  <div class="controls">
    <button type="button" class="btn" onclick={() => void copy(token)}>Copy token</button>
    <button type="button" class="btn" onclick={() => (issued = null)}>Hide</button>
  </div>
  <p class="note" aria-live="polite">{told}</p>
{/if}
{#if failed}<p class="warning" role="alert">Couldn't create a token: {failed}</p>{/if}

<style>
  .grow {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .controls {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warning {
    color: var(--warn);
    font-size: 12.5px;
  }

  fieldset {
    display: flex;
    flex-direction: column;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  .choice {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 40px;
  }

  input[type="text"] {
    min-height: 40px;
    padding: 4px 8px;
    background: var(--glass-solid);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  textarea {
    width: 100%;
    padding: 8px 10px;
    background: var(--well);
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    color: var(--text);
    font-size: 12px;
    word-break: break-all;
    resize: vertical;
  }
</style>
