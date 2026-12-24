<!--
  Programs outside FOLO that send frames, and the tokens they use (ADR-0050). A
  new token is in the node's answer and nowhere else, so it goes to the page,
  which shows it apart from this card: folding the card can't lose it.
-->
<script lang="ts">
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import Row from "../components/Row.svelte";
  import type { Session } from "../stores/session";
  import { toast } from "../stores/toasts";
  import {
    askable,
    drawsOn,
    issueFailure,
    lastUsed,
    MOST_SURFACES,
    places,
    unlimited,
    type IngestToken,
    type IssuedToken,
  } from "./ingest";
  import { rankedSurfaces } from "./sources";

  interface Props {
    session: Session;
    /** On a source: programs on this computer only, for whatever its controller assigns. */
    local: boolean;
    /** The tokens as last read, for the priority lists. */
    tokens: readonly IngestToken[];
    /** The token that the page shows. */
    issued: IssuedToken | null;
    onissued: (issued: IssuedToken | null) => void;
  }

  let { session, local, tokens = $bindable(), issued, onissued }: Props = $props();

  // svelte-ignore state_referenced_locally
  const zones = session.zones;
  const surfaces = $derived(rankedSurfaces($zones.doc?.zones ?? []));

  let name = $state("");
  let chosen = $state<string[]>([]);
  const open = $derived(unlimited($zones.doc?.zones ?? [], places(surfaces, chosen)));
  const mixed = $derived(surfaces.filter((s) => s.blend && chosen.includes(s.key)));
  let failed = $state("");
  let unread = $state("");
  let busy = $state(false);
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

  async function create(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    const wanted = name.trim();
    if (!askable(wanted, chosen, local) || busy) return;
    busy = true;
    failed = "";
    try {
      const body = local ? { name: wanted } : { name: wanted, surfaces: places(surfaces, chosen) };
      onissued(await session.client.post("/ingest/tokens", { body }));
      name = "";
      chosen = [];
    } catch (cause) {
      failed = issueFailure(cause, wanted);
    } finally {
      busy = false;
    }
    await read();
  }

  function limitFlashes(): void {
    for (const { id } of open) {
      zones.edit(id, (doc) => {
        const zone = doc.zones.find((z) => z.id === id);
        if (zone) zone.flash_limiter.enabled = true;
      });
    }
  }

  async function revoke(token: IngestToken): Promise<void> {
    try {
      await session.client.delete("/ingest/tokens/{id}", { path: { id: token.id } });
      if (issued?.info.id === token.id) onissued(null);
    } catch (cause) {
      toast(`Couldn't revoke the token of ${token.name}: ${(cause as Error).message}`);
    }
    await read();
  }
</script>

<p class="note">
  {#if local}
    A program on this computer can send its own frames for the surfaces your controller assigned here. They replace this
    computer's effects while they arrive. Tokens tell programs apart, but don't keep any out: every program on this
    computer can use FOLO without a key, and could make its own.
  {:else}
    A program outside FOLO, such as a game or a script, can draw on the surfaces you choose. It starts last in their
    priority, and you can move it up there.
  {/if}
</p>

{#each tokens as token (token.id)}
  <Row>
    <span class="grow">
      <bdi>{token.name}</bdi>
      <span class="note">{drawsOn(token, surfaces)}</span>
      <span class="note">{lastUsed(token)}</span>
    </span>
    <ConfirmButton label="Revoke" confirm="Revoke it?" about={token.name} onconfirm={() => void revoke(token)} />
  </Row>
{/each}
{#if unread}
  <p class="warning" role="alert">Couldn't list the tokens: {unread}</p>
  <button type="button" class="btn start" onclick={() => void read()}>Try again</button>
{/if}

{#if !issued}
  <h3 class="section-label">Add a program</h3>
  <form onsubmit={(event) => void create(event)}>
    <input
      type="text"
      aria-label="Program"
      placeholder="Program, for example Light script"
      autocomplete="off"
      bind:value={name}
    />
    {#if !local}
      <fieldset>
        <legend class="note">Surfaces it may draw on, up to {MOST_SURFACES}</legend>
        {#each surfaces as surface (surface.key)}
          <label class="choice">
            <input type="checkbox" value={surface.key} bind:group={chosen} />
            {surface.title}
          </label>
        {:else}
          <p class="note">There is no zone yet.</p>
        {/each}
      </fieldset>
    {/if}
    {#if mixed.length}
      <p class="note">
        {mixed.map((s) => s.title).join(", ")} blends every active source, so the program shows there as soon as it sends,
        over your scene, whatever its place.
      </p>
    {/if}
    <p class="warning">
      A program can flash the lights quickly, and flashing lights can trigger seizures in some people.
      {#if local}
        Whether FOLO limits that is set for each zone on the controller. It is off unless someone turned it on.
      {:else if open.length}
        The flash limiter is off in {open.map((zone) => zone.name).join(", ")}, so nothing would hold it back there.
      {:else if chosen.length}
        The flash limiter is on where this program may draw, and holds it to 3 flashes a second.
      {/if}
    </p>
    {#if open.length}
      <button type="button" class="btn start" onclick={limitFlashes}>Turn on the flash limiter there</button>
    {/if}
    <button type="submit" class="btn start" disabled={busy || !askable(name, chosen, local)}>Create token</button>
  </form>
{/if}
{#if failed}<p class="warning" role="alert">{failed}</p>{/if}

<style>
  .grow {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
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

  .start {
    align-self: flex-start;
  }

  form,
  fieldset {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  fieldset {
    gap: 0;
  }

  .choice {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 40px;
    overflow-wrap: anywhere;
  }

  [type="checkbox"] {
    flex: none;
    width: 18px;
    height: 18px;
    accent-color: var(--accent);
  }

  [type="text"] {
    min-height: 40px;
    padding: 4px 8px;
    background: var(--glass-solid);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  @media (pointer: coarse) {
    .choice,
    [type="text"] {
      min-height: 48px;
    }
  }
</style>
