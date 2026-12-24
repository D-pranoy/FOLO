<!--
  Devices that ask for a key and can't scan a code, such as Home Assistant. No
  live event tells of a request, so the list is read every few seconds, only
  while this is open and the page is in view. Names come from whoever asks.
-->
<script lang="ts">
  import Choice from "../components/Choice.svelte";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import type { Session } from "../stores/session";
  import { toast } from "../stores/toasts";
  import { SCOPES, type Scope } from "./access";
  import { decisionFailure, POLL_MS, timeLeft, type KeyRequest } from "./clients";
  import { decide, keepPicks, pick, requestKey } from "./requests";

  interface Props {
    session: Session;
    /** A key was made. */
    onapproved: () => void;
  }

  let { session, onapproved }: Props = $props();

  let requests = $state.raw<readonly KeyRequest[]>([]);
  let readAt = $state(0);
  let unread = $state("");
  let failed = $state("");
  let deciding = $state("");
  /** What was picked, by request and not by id: an id can come back with another device. */
  let picks = $state.raw<ReadonlyMap<string, Scope>>(new Map());
  let asked = 0;

  async function read(): Promise<void> {
    const mine = ++asked;
    try {
      const answer = await session.client.get("/auth/requests");
      if (mine !== asked) return;
      requests = answer;
      picks = keepPicks(picks, answer);
      readAt = Date.now();
      unread = "";
    } catch (cause) {
      if (mine === asked) unread = (cause as Error).message;
    }
  }

  $effect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    async function poll(): Promise<void> {
      clearTimeout(timer);
      if (document.hidden) return;
      await read();
      clearTimeout(timer);
      if (!stopped && !document.hidden) timer = setTimeout(() => void poll(), POLL_MS);
    }
    const seen = (): void => void poll();
    document.addEventListener("visibilitychange", seen);
    void poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", seen);
    };
  });

  /** `scope` is what the request shows at the click; `null` rejects it. */
  async function settle(request: KeyRequest, scope: Scope | null): Promise<void> {
    deciding = request.id;
    failed = "";
    try {
      await decide(session.client, request, scope);
      if (scope) toast(`${request.name || "The device"} has access now`);
    } catch (cause) {
      failed = decisionFailure(cause, scope !== null);
    } finally {
      deciding = "";
    }
    // Also after a failure: the answer may be all that was lost
    if (scope) onapproved();
    await read();
  }
</script>

<div class="list" aria-live="polite">
  {#each requests as request (requestKey(request))}
    {const scope = $derived(picks.get(requestKey(request)) ?? "control")}
    <div class="request" role="group" aria-label="Request {request.id}">
      <p>
        <strong><bdi>{request.name || "Unnamed device"}</bdi></strong>
        <span class="note">from {request.address}, {timeLeft(request.expires, readAt)}</span>
      </p>
      <p class="id mono">{request.id}</p>
      <p class="note">Approve only if the device shows this same id.</p>
      <Choice
        label="What it may do"
        options={SCOPES}
        value={scope}
        onchange={(value) => (picks = pick(picks, request, value))}
      />
      <div class="actions">
        <!-- Another pick asks for the second click again -->
        {#key scope}
          <ConfirmButton
            label="Approve"
            confirm="Same id there?"
            about={request.id}
            danger={false}
            disabled={!!deciding}
            pause={600}
            onconfirm={() => void settle(request, scope)}
          />
        {/key}
        <button
          type="button"
          class="btn danger"
          aria-label="Reject {request.id}"
          disabled={!!deciding}
          onclick={() => void settle(request, null)}
        >
          Reject
        </button>
      </div>
    </div>
  {:else}
    <p class="note">No device is asking. A device that can't take a code, such as Home Assistant, appears here.</p>
  {/each}
</div>
{#if failed}<p class="warning" role="alert">{failed}</p>{/if}
{#if unread}<p class="warning" role="alert">Couldn't read the requests: {unread}</p>{/if}

<style>
  .list {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .request {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px;
    background: var(--panel-2);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-row);
    overflow-wrap: anywhere;
  }

  .id {
    font-size: 18px;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warning {
    color: var(--warn);
    font-size: 12.5px;
  }
</style>
