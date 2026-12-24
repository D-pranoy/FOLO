<!--
  The devices with a key, and adding one. A new key is in the node's answer and
  nowhere else, so it goes to the page, which shows it apart from this card:
  folding the card or a change of scope can't lose it.
-->
<script lang="ts">
  import Choice from "../components/Choice.svelte";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import Row from "../components/Row.svelte";
  import type { Session } from "../stores/session";
  import { toast } from "../stores/toasts";
  import { SCOPES, scopeName, type Scope } from "./access";
  import {
    goodName,
    issueFailure,
    lastAdmin,
    lastUsed,
    MAX_NAME,
    reachable,
    type ClientInfo,
    type IssuedClient,
  } from "./clients";

  interface Props {
    session: Session;
    /** Changes when a key was made elsewhere on the page: the list is read again. */
    changed?: number;
    /** The device whose code the page shows. */
    issued: IssuedClient | null;
    onissued: (issued: IssuedClient | null) => void;
  }

  let { session, changed = 0, issued, onissued }: Props = $props();

  // svelte-ignore state_referenced_locally
  const app = session.app;
  let clients = $state.raw<readonly ClientInfo[] | null>(null);
  let unread = $state("");
  let readAt = $state(0);
  let asked = 0;

  let name = $state("");
  let scope = $state<Scope>("control");
  let busy = $state(false);
  let failed = $state("");

  const system = $derived($app.system);

  async function read(): Promise<void> {
    const mine = ++asked;
    try {
      const answer = await session.client.get("/clients");
      if (mine !== asked) return;
      clients = answer;
      readAt = Date.now();
      unread = "";
    } catch (cause) {
      if (mine === asked) unread = (cause as Error).message;
    }
  }

  $effect(() => {
    void changed;
    void read();
  });

  async function add(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    const wanted = name.trim();
    if (!goodName(wanted) || busy) return;
    busy = true;
    failed = "";
    try {
      onissued(await session.client.post("/clients", { body: { name: wanted, scope } }));
      name = "";
      // Admin is picked each time, never left on for the next device
      scope = "control";
    } catch (cause) {
      failed = issueFailure(cause, wanted);
    } finally {
      busy = false;
    }
    await read();
  }

  async function revoke(client: ClientInfo): Promise<void> {
    try {
      await session.client.delete("/clients/{id}", { path: { id: client.id } });
      if (issued?.client.id === client.id) onissued(null);
      toast(`${client.name} has no access any more`);
    } catch (cause) {
      toast(`Couldn't remove ${client.name}: ${(cause as Error).message}`);
    }
    await read();
  }
</script>

{#each clients ?? [] as client (client.id)}
  <Row>
    <span class="grow">
      <bdi>{client.name || "Unnamed device"}</bdi>
      <span class="note">{scopeName(client.scope)}, {lastUsed(client, readAt)}</span>
    </span>
    <ConfirmButton
      label="Remove"
      confirm={lastAdmin(clients ?? [], client) ? "Remove the last admin?" : "Remove access?"}
      about={client.name || "Unnamed device"}
      onconfirm={() => void revoke(client)}
    />
  </Row>
{:else}
  {#if clients}<p class="note">No device has a key yet.</p>{/if}
{/each}
{#if clients?.length}
  <p class="note">
    Removing a device signs it out at once, this browser too if the key is its own. Without any admin device, new ones
    can only be added on the computer FOLO runs on.
  </p>
{/if}
{#if unread}
  <p class="warning" role="alert">Couldn't list the devices: {unread}</p>
  <button type="button" class="btn start" onclick={() => void read()}>Try again</button>
{/if}

{#if !issued}
  <h3 class="section-label">Add a device</h3>
  {#if system && !reachable(system)}
    <p class="warning">
      Other devices can't reach FOLO: remote access is
      {system.remote_access.enabled ? "on, but waits for FOLO to restart." : "off. Turn it on first."}
    </p>
  {/if}
  <form onsubmit={(event) => void add(event)}>
    <input
      aria-label="Name of the device"
      placeholder="Name, for example Kitchen tablet"
      maxlength={MAX_NAME * 2}
      autocomplete="off"
      bind:value={name}
    />
    <Choice label="What it may do" options={SCOPES} value={scope} onchange={(value) => (scope = value)} />
    <p class="note">{SCOPES.find(([value]) => value === scope)?.[2]}</p>
    <button type="submit" class="btn start" disabled={!goodName(name) || busy}>Add a device</button>
  </form>
{/if}
{#if failed}<p class="warning" role="alert">{failed}</p>{/if}

<style>
  .grow {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  input {
    min-height: 40px;
    padding: 4px 8px;
    background: var(--glass-solid);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warning {
    color: var(--warn);
    font-size: 12.5px;
  }

  .start {
    align-self: flex-start;
  }
</style>
