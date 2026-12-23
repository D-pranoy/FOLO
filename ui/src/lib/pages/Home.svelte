<!-- Home: the zone that plays, with its controls. -->
<script lang="ts">
  import Panel from "../components/Panel.svelte";
  import Segmented from "../components/Segmented.svelte";
  import type { Reaction } from "../logic/reactions";
  import { uniqueName } from "../logic/segments";
  import type { Session } from "../stores/session";
  import MusicZone from "./MusicZone.svelte";

  interface Props {
    session: Session;
    palettes: ReadonlyMap<string, readonly string[]>;
    reactions: readonly Reaction[];
    /** The id of the zone shown. */
    picked: string;
  }

  let { session, palettes, reactions, picked = $bindable() }: Props = $props();

  // svelte-ignore state_referenced_locally
  const zones = session.zones;

  // Zones with a strip; the music zone first
  const playable = $derived(
    ($zones.doc?.zones ?? [])
      .filter((z) => z.surfaces.some((s) => s.kind === "strip"))
      .sort((a, b) => Number(b.type === "music") - Number(a.type === "music")),
  );
  // Two zones may have one name, so each is picked by its id
  const names = $derived(
    playable.reduce<{ name: string; id: string }[]>(
      (made, z) => [...made, { id: z.id, name: uniqueName(made, z.name) }],
      [],
    ),
  );
  const zone = $derived(playable.find((z) => z.id === picked) ?? playable[0]);
  const surface = $derived(zone?.surfaces.find((s) => s.kind === "strip"));
</script>

{#if playable.length > 1}
  <Segmented
    label="Zone"
    options={names.map((n) => n.name)}
    bind:value={
      () => names.find((n) => n.id === zone?.id)?.name ?? "",
      (v) => (picked = names.find((n) => n.name === v)?.id ?? "")
    }
  />
{/if}

{#if zone && surface}
  {#key `${zone.id}/${surface.id}/${surface.sources[0] ?? ""}`}
    <MusicZone {session} {zone} {surface} {palettes} {reactions} />
  {/key}
{:else}
  <Panel title="No zone yet">
    <p>There is no zone with a light strip to show. Zone setup is still being built in this interface.</p>
  </Panel>
{/if}
