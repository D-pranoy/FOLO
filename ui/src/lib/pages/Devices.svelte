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
  // eslint-disable-next-line svelte/no-unused-props
  let { session }: Props = $props();
</script>

<DevicesPage {session} />
