<!-- The Zones section: setting up zones and testing their lights. -->
<script lang="ts">
  import ZonesPage from "../zones/ZonesPage.svelte";
  import type { Session } from "../stores/session";

  interface Props {
    session: Session;
    /** Whether the Advanced switch is on. */
    advanced: boolean;
  }

  // Nothing here is advanced yet
  let { session }: Props = $props();
</script>

<h2>Zones</h2>
<ZonesPage {session} />

<style>
  h2 {
    font-size: 16px;
  }
</style>
