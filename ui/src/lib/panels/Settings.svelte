<!-- Settings of the zone and the whole setup (parity checklist §13). -->
<script lang="ts">
  import type { Zone } from "../api/types";
  import Switch from "../components/Switch.svelte";
  import type { Session } from "../stores/session";

  interface Props {
    session: Session;
    zone: Zone;
    surface: Zone["surfaces"][number];
    onzone: (change: (zone: Zone) => void) => void;
  }

  let { session, zone, surface, onzone }: Props = $props();

  // svelte-ignore state_referenced_locally
  const zones = session.zones;
  const limited = $derived(!!$zones.doc?.zones.every((z) => z.flash_limiter.enabled));

  // A zone is saved by its id, so each one is edited by itself
  function limit(enabled: boolean): void {
    for (const each of $zones.doc?.zones ?? []) {
      zones.edit(each.id, (doc) => {
        const target = doc.zones.find((z) => z.id === each.id);
        if (target) target.flash_limiter.enabled = enabled;
      });
    }
  }

  const background = (color: string): void =>
    onzone((z) => {
      for (const s of z.surfaces) if (s.id === surface.id) s.background = color;
    });
</script>

<div class="body">
  <label class="row">
    <span>Background</span>
    <input
      type="color"
      value={surface.background.toLowerCase()}
      oninput={(event) => background(event.currentTarget.value.toUpperCase())}
    />
    <span class="note">LEDs outside segments</span>
  </label>
  <p class="row"><span>LEDs</span> <span class="mono">{surface.resolution.width}</span></p>
  <p class="note">{zone.name} has {zone.targets.length} light{zone.targets.length === 1 ? "" : "s"}.</p>
  <p class="warning" id="photosensitivity-warning" tabindex="-1">
    <strong>Photosensitivity warning.</strong> Lights driven by FOLO can flash quickly and in patterns. For a small number
    of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and
    see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation
    or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and
    turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.
  </p>
  <Switch label="Limit flashes in all zones" checked={limited} onchange={limit} />
</div>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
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

  .warning {
    color: var(--warn);
    font-size: 12.5px;
  }
</style>
