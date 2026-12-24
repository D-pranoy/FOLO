<!--
  The System section: status, updates, logs, backup and restore. Client devices, keys and
  remote access arrive with RB-15.
-->
<script lang="ts">
  import Card from "../components/Card.svelte";
  import type { Session } from "../stores/session";
  import Backup from "./Backup.svelte";
  import Logs from "./Logs.svelte";
  import Status from "./Status.svelte";
  import Updates from "./Updates.svelte";

  interface Props {
    session: Session;
  }

  let { session }: Props = $props();
</script>

<Card title="Status" key="system-status">
  <Status {session} />
</Card>
<Card title="Updates" key="system-updates">
  <Updates {session} />
</Card>
<Card title="Logs" key="system-logs" folded>
  <Logs {session} />
</Card>
<Card title="Backup and restore" key="system-backup">
  <Backup {session} />
</Card>
