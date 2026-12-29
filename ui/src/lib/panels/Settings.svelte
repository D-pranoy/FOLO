<!-- Settings of the zone and the whole setup (parity checklist §13). -->
<script lang="ts">
  import type { Zone } from "../api/types";
  import { characterKeys, setCharacterKeys } from "../a11y/shortcuts";
  import Switch from "../components/Switch.svelte";
  import { routeHref } from "../logic/routes";
  import { limiterOf, type Session } from "../stores/session";
  import LedCount from "../zones/LedCount.svelte";

  interface Props {
    session: Session;
    zone: Zone;
    surface: Zone["surfaces"][number];
  }

  let { session, zone, surface }: Props = $props();

  // svelte-ignore state_referenced_locally
  const zones = session.zones;
  const limited = $derived(!!$zones.doc?.zones.every((z) => z.flash_limiter.enabled));

  // The strips that show this surface
  const lights = $derived(
    zone.targets.filter(
      (t) => t.geometry.kind === "line" && zone.mappings.some((m) => m.surface === surface.id && m.target === t.id),
    ),
  );

  // A zone is saved by its id, so each one is edited by itself. Only an edit
  // with this name sends the limiter (ADR-0049 D22)
  function limit(enabled: boolean): void {
    for (const each of $zones.doc?.zones ?? []) {
      zones.edit(limiterOf(each.id), (doc) => {
        const target = doc.zones.find((z) => z.id === each.id);
        if (target) target.flash_limiter.enabled = enabled;
      });
    }
  }
</script>

<div class="body">
  <p class="row"><span>LEDs</span> <span class="mono">{surface.resolution.width}</span></p>
  {#each lights as light (light.id)}
    <div class="row">
      {#if lights.length > 1}<span>{light.name}</span>{/if}
      <LedCount {session} {zone} {light} />
    </div>
  {/each}
  <p class="note">
    How FOLO reaches a device (address, rate and the like) is under <a class="link" href={routeHref("devices")}>
      Devices
    </a>.
  </p>
  <p class="note">{zone.name} has {zone.targets.length} light{zone.targets.length === 1 ? "" : "s"}.</p>
  <p class="warning" id="photosensitivity-warning" tabindex="-1">
    <strong>Photosensitivity warning.</strong> Lights driven by FOLO can flash quickly and in patterns. For a small number
    of people, flashing lights can trigger seizures, including in people with no history of epilepsy. Stop using FOLO and
    see a doctor if you or anyone watching feel dizzy, have altered vision, eye or face twitching, jerking or shaking, disorientation
    or loss of awareness. If you or anyone in your household has had a seizure or epilepsy, talk to a doctor before use, and
    turn on the flash limiter, which keeps large brightness changes to 3 a second or fewer.
  </p>
  <Switch label="Limit flashes in all zones" checked={limited} onchange={limit} />
  <Switch label="Change the brightness with the [ and ] keys" checked={$characterKeys} onchange={setCharacterKeys} />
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

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warning {
    color: var(--warn);
    font-size: 12.5px;
  }
</style>
