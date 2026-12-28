<!-- Says a lost connection and a failed save, and when each is over; the pills show them. -->
<script lang="ts">
  import { connectionSaid, saveSaid } from "../a11y/announce";
  import Live from "./Live.svelte";

  let { connection, save }: { connection: string; save: string } = $props();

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
