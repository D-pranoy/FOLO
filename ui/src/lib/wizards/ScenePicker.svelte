<!-- Picks the scene a zone plays, by name. Choosing one applies it at once. -->
<script lang="ts">
  import type { Zone } from "../api/types";
  import Pill from "../components/Pill.svelte";
  import Row from "../components/Row.svelte";
  import {
    entrySegments,
    flashes,
    fullRef,
    groupsOf,
    matches,
    toEntry,
    type Category,
    type Entry,
  } from "../logic/library";
  import type { Session } from "../stores/session";

  interface Props {
    session: Session;
    zone: Zone;
  }

  let { session, zone }: Props = $props();

  // svelte-ignore state_referenced_locally
  const show = session.show;

  let entries = $state.raw<readonly Entry[]>([]);
  let categories = $state.raw<readonly Category[]>([]);
  let query = $state("");
  let busy = $state(false);
  let failed = $state("");
  let applied = $state("");

  async function load(): Promise<void> {
    try {
      const items = await session.client.get("/library/items", { query: { type: "scenes" } });
      entries = items.map(toEntry);
      const core = await session.client.get("/library/packs/{pack}", { path: { pack: "folo/core" } });
      categories = (core as unknown as { categories?: Category[] }).categories ?? [];
    } catch (cause) {
      // Without the categories the scenes are still listed, in one group
      if (!entries.length) failed = `Couldn't load the scenes: ${(cause as Error).message}`;
    }
  }
  $effect(() => void load());

  const groups = $derived(
    groupsOf(entries, categories, fullRef($show.doc?.default_scene ?? ""))
      .map((g) => ({ ...g, entries: g.entries.filter((e) => matches(e, g.name, [], query.trim())) }))
      .filter((g) => g.entries.length),
  );
  const playing = $derived($show.doc?.scenes.find((s) => s.id === $show.doc?.active[zone.id])?.name);
  const flashing = $derived(
    new Set(entries.filter((e) => flashes(entrySegments(e, e.ledCount || 60))).map((e) => e.ref)),
  );

  async function apply(entry: Entry): Promise<void> {
    busy = true;
    failed = "";
    try {
      await session.run((client) =>
        client.post("/scenes/{ref}/apply", { path: { ref: entry.ref }, body: { zone: zone.id } }),
      );
      applied = entry.ref;
    } catch (cause) {
      failed = `Couldn't apply ${entry.name}: ${(cause as Error).message}`;
    }
    busy = false;
  }
</script>

<p role="status">{zone.name} plays {playing ?? "no scene yet"}.</p>
<input aria-label="Search the scenes" placeholder="Search" type="search" bind:value={query} />
<div class="list">
  {#each groups as group (group.id)}
    <h3 class="section-label">{group.name}</h3>
    {#each group.entries as entry (entry.ref)}
      <Row selected={applied === entry.ref} onclick={() => !busy && void apply(entry)}>
        <span class="grow">
          <strong>{entry.name}</strong>
          {#if entry.description}<span class="note">{entry.description}</span>{/if}
        </span>
        {#if flashing.has(entry.ref)}<Pill label="Flashing" status="warn" />{/if}
      </Row>
    {/each}
  {:else}
    {#if entries.length}<p class="note">No scene matches.</p>{/if}
  {/each}
</div>
{#if failed}<p class="problem" role="alert">{failed}</p>{/if}

<style>
  .list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 46vh;
    overflow-y: auto;
  }

  /* The list scrolls; its rows keep their height */
  .list > :global(*) {
    flex: none;
  }

  .grow {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }

  input {
    min-height: 40px;
    padding: 4px 10px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .problem {
    color: var(--err-text);
  }
</style>
