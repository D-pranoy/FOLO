<!-- The Devices section: providers, discovery and basic administration. -->
<script lang="ts">
  import DevicesPage from "../devices/DevicesPage.svelte";
  import type { Session } from "../stores/session";

  interface Props {
    session: Session;
    /** Whether the Advanced switch is on. */
    advanced: boolean;
  }

  // Nothing here is advanced yet
  let { session }: Props = $props();
</script>

<h2>Devices</h2>
<DevicesPage {session} />

<style>
  h2 {
    font-size: 16px;
  }
</style>
