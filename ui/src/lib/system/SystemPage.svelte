<!--
  The System section: status, client devices and remote access (src/lib/access/),
  updates, logs, backup and restore, and the role.
-->
<script lang="ts">
  import { needsNoKey, type Scope } from "../access/access";
  import AdminOnly from "../access/AdminOnly.svelte";
  import type { IssuedClient } from "../access/clients";
  import Clients from "../access/Clients.svelte";
  import IssuedCode from "../access/IssuedCode.svelte";
  import RemoteAccess from "../access/RemoteAccess.svelte";
  import Requests from "../access/Requests.svelte";
  import ThisBrowser from "../access/ThisBrowser.svelte";
  import Card from "../components/Card.svelte";
  import type { Session } from "../stores/session";
  import Backup from "./Backup.svelte";
  import Logs from "./Logs.svelte";
  import Role from "./Role.svelte";
  import Status from "./Status.svelte";
  import Updates from "./Updates.svelte";

  interface Props {
    session: Session;
    scope: Scope;
  }

  let { session, scope }: Props = $props();

  // svelte-ignore state_referenced_locally
  const app = session.app;
  const admin = $derived(scope === "admin");
  // Only a controller has clients; a source answers its own computer only
  const controller = $derived($app.info?.role === "controller");
  // Null until the node has said it: then a browser with a session gets its way out
  let local = $state<boolean | null>(null);
  $effect(() => {
    let current = true;
    void needsNoKey(session.client, location.hostname).then((answer) => {
      if (current) local = answer;
    });
    return () => (current = false);
  });
  let approved = $state(0);
  // Held here and not in its card, which can fold or go with the scope
  let issued = $state.raw<IssuedClient | null>(null);
</script>

<Card title="Status" key="system-status">
  <Status {session} />
</Card>
{#if issued}
  <IssuedCode {issued} onhide={() => (issued = null)} />
{/if}
{#if controller}
  {#if local === false}
    <Card title="This browser" key="system-this-browser">
      <ThisBrowser {session} {scope} />
    </Card>
  {/if}
  <Card title="Devices with access" key="system-clients">
    {#if admin}
      <Clients {session} changed={approved} {issued} onissued={(made) => (issued = made)} />
    {:else}
      <AdminOnly what="Seeing and adding devices" />
    {/if}
  </Card>
  <Card title="Devices asking for access" key="system-requests">
    {#if admin}
      <Requests {session} onapproved={() => approved++} />
    {:else}
      <AdminOnly what="Approving devices" />
    {/if}
  </Card>
  <Card title="Remote access" key="system-remote-access">
    {#if !admin}
      <AdminOnly what="Changing remote access" />
    {:else if $app.system}
      <RemoteAccess {session} system={$app.system} local={local === true} />
    {/if}
  </Card>
{/if}
<Card title="Updates" key="system-updates">
  {#if admin}<Updates {session} />{:else}<AdminOnly what="Updating FOLO" />{/if}
</Card>
<Card title="Logs" key="system-logs" folded>
  {#if admin}<Logs {session} />{:else}<AdminOnly what="Reading the log" />{/if}
</Card>
<Card title="Backup and restore" key="system-backup">
  {#if admin}<Backup {session} />{:else}<AdminOnly what="Backing up and restoring" />{/if}
</Card>
{#if $app.info}
  <Card title={$app.info.role === "source" ? "Leave controller" : "Join another controller"} key="system-role" folded>
    {#if admin}<Role {session} />{:else}<AdminOnly what="Changing what this node is" />{/if}
  </Card>
{/if}
