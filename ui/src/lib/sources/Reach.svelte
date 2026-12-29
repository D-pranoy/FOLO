<!-- Which surfaces a source drives: a switch for each. The order stays with Priority. -->
<script lang="ts">
  import Switch from "../components/Switch.svelte";
  import type { Session } from "../stores/session";
  import { rankedSurfaces, type Ranked } from "./sources";

  interface Props {
    session: Session;
    /** The source's id. */
    source: string;
  }

  let { session, source }: Props = $props();

  // svelte-ignore state_referenced_locally
  const zones = session.zones;
  const surfaces = $derived(rankedSurfaces($zones.doc?.zones ?? []));

  function set(at: Ranked, on: boolean): void {
    zones.edit(at.zoneId, (doc) => {
      const surface = doc.zones.find((z) => z.id === at.zoneId)?.surfaces.find((s) => s.id === at.surfaceId);
      if (!surface) return;
      const others = surface.sources.filter((id) => id !== source);
      surface.sources = on ? [...others, source] : others;
    });
  }
</script>

{#each surfaces as at (at.key)}
  <Switch label={at.title} checked={at.sources.includes(source)} onchange={(on) => set(at, on)} />
{:else}
  <p>There is no zone yet. Once there is one, choose its sources in Sources, Priority.</p>
{/each}
{#if surfaces.length}
  <p class="note">Where several sources play at once, the first one in Sources, Priority wins.</p>
{/if}

<style>
  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
