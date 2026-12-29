<!-- Says a lost connection, a failed save and a source that asks to join; the pills show them. -->
<script lang="ts">
  import { askingSaid, connectionSaid, saveSaid } from "../a11y/announce";
  import Live from "./Live.svelte";

  let { connection, save, asking = 0 }: { connection: string; save: string; asking?: number } = $props();

  // What a page starts as isn't news
  let connected = $state("Online");
  let saved = $state("Changes saved");
  $effect.pre(() => {
    connected = connectionSaid(connected, connection);
    saved = saveSaid(saved, save);
  });
</script>

<Live text={connected} />
<Live text={saved} />
<!-- Not that it stopped asking: whoever answered it knows, and an old request just ends -->
<Live text={asking ? askingSaid(asking) : ""} />
