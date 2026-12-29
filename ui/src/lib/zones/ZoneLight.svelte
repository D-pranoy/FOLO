<!-- A zone's reactive mode, ambient light and background (ui.md#navigation, Zones). -->
<script lang="ts">
  import type { Zone } from "../api/types";
  import AmbientLight from "../panels/AmbientLight.svelte";
  import type { Session } from "../stores/session";

  let { session, zone }: { session: Session; zone: Zone } = $props();

  const strips = $derived(zone.surfaces.filter((s) => s.kind === "strip"));
  // The media of the source that drives the zone says whether it is paused
  const sourceId = $derived((strips[0] ?? zone.surfaces[0])?.sources[0] ?? "local");

  function write(change: (now: Zone) => void): void {
    session.zones.edit(zone.id, (doc) => {
      const target = doc.zones.find((z) => z.id === zone.id);
      if (target) change(target);
    });
  }

  const background = (id: string, color: string): void =>
    write((z) => {
      for (const s of z.surfaces) if (s.id === id) s.background = color;
    });
</script>

<AmbientLight
  {session}
  {zone}
  {sourceId}
  startDrag={() => session.drag()}
  onreactive={(mode) => write((z) => (z.reactive = mode))}
  onchange={(ambient) => write((z) => (z.ambient = ambient))}
/>
{#each strips as surface (surface.id)}
  <label class="row">
    <span>{strips.length > 1 ? `Background of ${surface.role}` : "Background"}</span>
    <input
      type="color"
      value={surface.background.toLowerCase()}
      oninput={(event) => background(surface.id, event.currentTarget.value.toUpperCase())}
    />
    <span class="note">LEDs outside segments</span>
  </label>
{/each}

<style>
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin-top: 10px;
  }

  input {
    width: 48px;
    height: 40px;
    padding: 0;
    background: none;
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
