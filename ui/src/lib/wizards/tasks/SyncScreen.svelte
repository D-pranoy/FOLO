<!-- Screen sync, as a task of its own; a source's Screens opens the same wizard for that source. -->
<script lang="ts">
  import type { TaskProps } from "../registry";
  import ScreenSync from "../screen/ScreenSync.svelte";

  let { session, onclose }: TaskProps = $props();
</script>

<ScreenSync {session} leave="Finish later" onclose={() => onclose()} />
