<!-- The zone a page works on, and how it is picked. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  import type { Zone } from "../api/types";
  import Card from "../components/Card.svelte";
  import Panel from "../components/Panel.svelte";
  import Segmented from "../components/Segmented.svelte";
  import { routeHref } from "../logic/routes";
  import { uniqueName } from "../logic/segments";
  import type { Session } from "../stores/session";

  interface Props {
    session: Session;
    /** A list says what each zone plays; tabs only name them. */
    picker: "list" | "tabs";
    /** The id of the zone shown. */
    picked: string;
    children: Snippet<[Zone, Zone["surfaces"][number]]>;
  }

  let { session, picker, picked = $bindable(), children }: Props = $props();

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

  // svelte-ignore state_referenced_locally
  const show = session.show;
  // svelte-ignore state_referenced_locally
  const sources = session.sources;

  /** The scene a zone plays and the source that drives it. */
  function playing(of: Zone): string {
    const scene = $show.doc?.scenes.find((s) => s.id === $show.doc?.active[of.id]);
    const id = of.surfaces.find((s) => s.kind === "strip")?.sources[0] ?? "local";
    const source = $sources.doc?.sources.find((s) => s.id === id);
    return `${scene?.name ?? "No scene"} · ${source?.name ?? (id === "local" ? "This computer" : "Unknown source")}`;
  }
</script>

{#if picker === "list" && playable.length}
  <Card title="Zones" key="zones">
    <ul>
      {#each playable as each, i (each.id)}
        <li>
          <button type="button" class="btn" aria-pressed={each.id === zone?.id} onclick={() => (picked = each.id)}>
            <strong>{names[i]?.name}</strong>
            <span>{playing(each)}</span>
          </button>
          <a
            class="btn"
            href={routeHref("scenes")}
            aria-label={`Scenes for ${names[i]?.name}`}
            onclick={() => (picked = each.id)}
          >
            Scenes
          </a>
        </li>
      {/each}
    </ul>
  </Card>
{:else if playable.length > 1}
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
    {@render children(zone, surface)}
  {/key}
{:else}
  <Panel title="No zone yet">
    <p>There is no zone with a light strip to show. Zone setup is still being built in this interface.</p>
  </Panel>
{/if}

<style>
  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(280px, 100%), 1fr));
    gap: 8px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    gap: 8px;
  }

  a {
    display: flex;
    flex: none;
    align-items: center;
    text-decoration: none;
  }

  button {
    display: flex;
    flex: 1;
    flex-wrap: wrap;
    align-items: baseline;
    align-content: center;
    gap: 10px;
    min-width: 0;
    min-height: 48px;
    text-align: left;
  }

  button[aria-pressed="true"] {
    border-color: var(--accent);
  }

  span {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
