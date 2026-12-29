<!-- Scenes: the gallery, and Edit, the advanced editor of a zone's scene. -->
<script lang="ts">
  import type { Reaction } from "../logic/reactions";
  import { routeHref } from "../logic/routes";
  import type { Session } from "../stores/session";
  import MusicZone from "./MusicZone.svelte";
  import PickedZone from "./PickedZone.svelte";

  interface Props {
    session: Session;
    palettes: ReadonlyMap<string, readonly string[]>;
    reactions: readonly Reaction[];
    /** The id of the zone shown. */
    picked: string;
    /** Whether the editor is open, not the gallery. */
    editing: boolean;
  }

  let { session, palettes, reactions, picked = $bindable(), editing }: Props = $props();
</script>

<nav aria-label="Scenes">
  <a class="btn" href={routeHref("scenes")} aria-current={editing ? undefined : "page"}>Gallery</a>
  <a class="btn" href={`${routeHref("scenes")}/edit`} aria-current={editing ? "page" : undefined}>Edit</a>
</nav>

<PickedZone {session} picker="tabs" bind:picked>
  {#snippet children(zone, surface)}
    <MusicZone view={editing ? "edit" : "gallery"} {session} {zone} {surface} {palettes} {reactions} />
  {/snippet}
</PickedZone>

<style>
  nav {
    display: flex;
    gap: 8px;
  }

  a {
    display: inline-flex;
    align-items: center;
    text-decoration: none;
  }

  a[aria-current="page"] {
    border-color: var(--accent);
  }
</style>
