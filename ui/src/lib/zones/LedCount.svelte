<!-- Reading a strip's LED count from its device again (parity checklist §13, "reload layout"). -->
<script lang="ts">
  import type { Zone } from "../api/types";
  import type { Session } from "../stores/session";
  import { toast, undoToast } from "../stores/toasts";
  import { countOf, type Target } from "./lights";
  import { MAX_LINE, resizeLine } from "./zone-edit";

  let { session, zone, light }: { session: Session; zone: Zone; light: Target } = $props();

  // svelte-ignore state_referenced_locally
  const documents = session.providers;
  const provider = $derived($documents.doc?.providers.find((p) => p.id === light.provider.instance));
  let busy = $state(false);

  function resize(leds: number): void {
    session.zones.edit(zone.id, (doc) => {
      doc.zones = doc.zones.map((z) => (z.id === zone.id ? resizeLine(z, light.id, leds) : z));
    });
  }

  async function read(): Promise<void> {
    if (light.geometry.kind !== "line") return;
    const [name, had] = [light.name, light.geometry.count];
    busy = true;
    try {
      const leds = await countOf(session.client, light);
      if (leds === null) toast(`The device no longer offers ${name}`);
      else if (leds > MAX_LINE && had === MAX_LINE)
        toast(`${name} has ${leds} LEDs. FOLO drives the first ${MAX_LINE}`);
      else if (leds === had) toast(`${name} still has ${leds} LEDs`);
      else {
        resize(leds);
        undoToast(`${name} has ${leds} LEDs now, not ${had}`, () => resize(had));
      }
    } catch (cause) {
      toast(`Couldn't read the LED count: ${(cause as Error).message}`);
    }
    busy = false;
  }
</script>

{#if provider?.kind === "wled"}
  <button type="button" class="btn" disabled={busy || !provider.enabled} onclick={() => void read()}>
    {busy ? "Reading…" : "Read the LED count again"}
  </button>
{:else if provider?.kind === "hyperion"}
  <span class="note">Follows Hyperion's LED count by itself.</span>
{/if}

<style>
  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
