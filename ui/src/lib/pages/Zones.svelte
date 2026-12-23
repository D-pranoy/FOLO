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
  // eslint-disable-next-line svelte/no-unused-props
  let { session }: Props = $props();
</script>

<ZonesPage {session} />
