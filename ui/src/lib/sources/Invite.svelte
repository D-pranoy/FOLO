<!--
  A source invite, made on the controller. The code works like a password, so it
  is only held here, and goes when it is hidden, cancelled or runs out.
-->
<script lang="ts">
  import type { components } from "../api/schema";
  import type { Session } from "../stores/session";
  import { toast } from "../stores/toasts";
  import InviteList from "./InviteList.svelte";

  interface Props {
    session: Session;
  }

  let { session }: Props = $props();

  const LIFETIMES: readonly (readonly [seconds: number, text: string])[] = [
    [600, "10 minutes"],
    [3600, "1 hour"],
    [86400, "1 day"],
  ];

  let uses = $state(1);
  let ttl = $state(600);
  let invite = $state.raw<components["schemas"]["Invite"] | null>(null);
  let failed = $state("");
  let busy = $state(false);

  async function create(): Promise<void> {
    busy = true;
    failed = "";
    try {
      invite = await session.client.post("/sources/invites", { body: { uses, ttl_s: ttl } });
    } catch (cause) {
      invite = null;
      failed = (cause as Error).message;
    } finally {
      busy = false;
    }
  }

  $effect(() => {
    if (!invite) return;
    const timer = setTimeout(() => (invite = null), Math.max(0, invite.expires * 1000 - Date.now()));
    return () => clearTimeout(timer);
  });

  async function copy(code: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(code);
      toast("Copied");
    } catch {
      // No clipboard over plain HTTP from another computer
      toast("Couldn't copy: select the code and copy it");
    }
  }
</script>

<div class="controls">
  <label class="note">
    Uses
    <input type="number" min="1" max="64" bind:value={uses} />
  </label>
  <label class="note">
    Valid for
    <select bind:value={ttl}>
      {#each LIFETIMES as [seconds, text] (seconds)}
        <option value={seconds}>{text}</option>
      {/each}
    </select>
  </label>
  <button
    type="button"
    class="btn"
    disabled={busy || !Number.isInteger(uses) || uses < 1 || uses > 64}
    onclick={() => void create()}
  >
    Create invite
  </button>
</div>
{#if uses > 1}
  <p class="note">Several uses are meant for a handover: keep the time short.</p>
{/if}

{#if invite}
  <p class="note">
    Paste this on the computer that should join. Treat it like a password. Valid until
    {new Date(invite.expires * 1000).toLocaleString()}.
  </p>
  <textarea readonly rows="4" aria-label="Invite code" onfocus={(event) => event.currentTarget.select()}
    >{invite.code}</textarea
  >
  <div class="controls">
    <button type="button" class="btn" onclick={() => invite && void copy(invite.code)}>Copy</button>
    <button type="button" class="btn" onclick={() => (invite = null)}>Hide</button>
  </div>
{/if}
{#if failed}<p class="warning" role="alert">Couldn't create an invite: {failed}</p>{/if}
<InviteList
  {session}
  made={invite?.id}
  oncancelled={(id) => {
    if (invite?.id === id) invite = null;
  }}
/>

<style>
  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warning {
    color: var(--warn);
    font-size: 12.5px;
  }

  input,
  select,
  textarea {
    padding: 4px 8px;
    background: var(--glass-solid);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  input,
  select {
    min-height: 40px;
  }

  input {
    width: 72px;
  }

  textarea {
    width: 100%;
    font: 12px var(--mono);
    word-break: break-all;
    resize: vertical;
  }
</style>
