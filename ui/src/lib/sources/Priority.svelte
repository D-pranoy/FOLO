<!-- Which sources drive each surface, and which one wins: the first active one in the list. -->
<script lang="ts">
  import Row from "../components/Row.svelte";
  import type { Session } from "../stores/session";
  import type { Source } from "../stores/source";
  import { programsFor, type IngestToken } from "./ingest";
  import { move, rankedSurfaces, sourceName, type Ranked } from "./sources";

  interface Props {
    session: Session;
    sources: readonly Source[];
    /** The programs that ingest frames: sources of the surfaces they may draw on. */
    programs: readonly IngestToken[];
  }

  let { session, sources, programs }: Props = $props();

  // svelte-ignore state_referenced_locally
  const zones = session.zones;
  const surfaces = $derived(rankedSurfaces($zones.doc?.zones ?? []));

  const nameOf = (id: string): string => sourceName(sources, id, programs);
  const addable = (at: Ranked): { id: string }[] =>
    [...sources, ...programsFor(programs, at.zoneId, at.surfaceId)].filter((s) => !at.sources.includes(s.id));

  function write(at: Ranked, next: string[]): void {
    zones.edit(at.zoneId, (doc) => {
      const surface = doc.zones.find((z) => z.id === at.zoneId)?.surfaces.find((s) => s.id === at.surfaceId);
      if (surface) surface.sources = next;
    });
  }
</script>

{#each surfaces as at (at.key)}
  <section aria-label={at.title}>
    <h3 class="section-label">{at.title}</h3>
    {#if at.blend}
      <p class="note">Every active source is blended here, so the order only decides what shows in silence.</p>
    {/if}
    {#each at.sources as id, i (id)}
      <Row>
        <span class="note mono">{i + 1}</span>
        <span class="grow">{nameOf(id)}</span>
        <span class="moves">
          <button
            type="button"
            class="btn"
            aria-label={`Move ${nameOf(id)} up in ${at.title}`}
            disabled={i === 0}
            onclick={() => write(at, move(at.sources, i, -1))}
          >
            ↑
          </button>
          <button
            type="button"
            class="btn"
            aria-label={`Move ${nameOf(id)} down in ${at.title}`}
            disabled={i === at.sources.length - 1}
            onclick={() => write(at, move(at.sources, i, 1))}
          >
            ↓
          </button>
          <button
            type="button"
            class="btn"
            aria-label={`Remove ${nameOf(id)} from ${at.title}`}
            onclick={() =>
              write(
                at,
                at.sources.filter((s) => s !== id),
              )}
          >
            Remove
          </button>
        </span>
      </Row>
    {:else}
      <p class="note">No source drives this surface.</p>
    {/each}
    {#if addable(at).length}
      <select
        aria-label={`Add a source to ${at.title}`}
        value=""
        onchange={(event) => {
          const id = event.currentTarget.value;
          event.currentTarget.value = "";
          if (id) write(at, [...at.sources, id]);
        }}
      >
        <option value="">Add a source…</option>
        {#each addable(at) as source (source.id)}
          <option value={source.id}>{nameOf(source.id)}</option>
        {/each}
      </select>
    {/if}
  </section>
{:else}
  <p class="note">There is no zone yet.</p>
{/each}

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  /* Together on a row of their own when the name needs the width */
  .moves {
    display: flex;
    gap: 8px;
  }

  .grow {
    flex: 1 1 140px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  select {
    align-self: flex-start;
    min-height: 40px;
    padding: 4px 8px;
    background: var(--glass-solid);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }
</style>
