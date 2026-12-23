<!-- Home: the zones, what they play, and the music (docs/architecture/ui.md#navigation). -->
<script lang="ts">
  import type { Reaction } from "../logic/reactions";
  import type { Session } from "../stores/session";
  import MusicZone from "./MusicZone.svelte";
  import PickedZone from "./PickedZone.svelte";

  interface Props {
    session: Session;
    palettes: ReadonlyMap<string, readonly string[]>;
    reactions: readonly Reaction[];
    /** The id of the zone shown. */
    picked: string;
  }

  let { session, palettes, reactions, picked = $bindable() }: Props = $props();
</script>

<PickedZone {session} picker="list" bind:picked>
  {#snippet children(zone, surface)}
    <MusicZone view="home" {session} {zone} {surface} {palettes} {reactions} />
  {/snippet}
</PickedZone>
