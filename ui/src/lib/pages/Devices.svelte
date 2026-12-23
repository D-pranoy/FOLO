<!-- The Devices section. Its contents come with RB-11's later steps. -->
<script lang="ts">
  import Panel from "../components/Panel.svelte";
  import type { Session } from "../stores/session";

  interface Props {
    session: Session;
    /** Whether the Advanced switch is on. */
    advanced: boolean;
  }

  // Declared for the contents to come
  // eslint-disable-next-line @typescript-eslint/no-unused-vars
  let _props: Props = $props();
</script>

<Panel title="Devices">
  <p>This section is still being built in this interface.</p>
</Panel>
