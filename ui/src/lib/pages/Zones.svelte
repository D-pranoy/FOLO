<!-- The Zones section: setting up zones and testing their lights. -->
<script lang="ts">
  import ZonesPage from "../zones/ZonesPage.svelte";
  import { subrouteOf } from "../logic/routes";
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
<!-- #/zones/<id> opens that zone: Home links to it -->
<ZonesPage {session} initial={subrouteOf(location.hash)} />

<style>
  h2 {
    font-size: 16px;
  }
</style>
