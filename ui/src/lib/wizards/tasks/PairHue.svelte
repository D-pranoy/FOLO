<!-- Pair a Hue bridge, as a task of its own (docs/integrations/hue.md#screens). -->
<script lang="ts">
  import { get } from "svelte/store";

  import { keepPairing, pairingDraft } from "../hue/draft";
  import HueWizard from "../hue/HueWizard.svelte";
  import type { TaskProps } from "../registry";

  let { session, onclose }: TaskProps = $props();

  const { instance, bridge } = pairingDraft();
  // svelte-ignore state_referenced_locally
  const added = !!get(session.providers).doc?.providers.some((p) => p.id === instance);
</script>

<HueWizard
  {session}
  leave="Finish later"
  {...added ? { instance } : {}}
  {...bridge ? { bridge } : {}}
  onchosen={keepPairing}
  onclose={(finished) => {
    if (finished) keepPairing("");
    onclose();
  }}
/>
