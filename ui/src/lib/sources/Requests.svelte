<!--
  On a controller: the sources that ask to join without an invite. An admin
  compares the code and lets one in, or rejects it (ADR-0045).
-->
<script lang="ts">
  import { ApiError } from "../api/client";
  import type { Session } from "../stores/session";
  import CompareCodes from "./CompareCodes.svelte";
  import {
    answered,
    follow,
    isOver,
    outcome,
    repeat,
    settling,
    timeLeft,
    type JoinRequest,
    type Shown,
  } from "./requests";
  import Stranger from "./Stranger.svelte";

  interface Props {
    session: Session;
    /** A source was paired: its node id. */
    onpaired?: (id: string) => void;
  }

  let { session, onpaired }: Props = $props();

  const WAITING_MS = 2000;
  const IDLE_MS = 5000;

  // svelte-ignore state_referenced_locally
  const live = session.live;

  let shown = $state.raw<Shown[]>([]);
  let limitedUntil = $state<number | undefined>(undefined);
  let failed = $state("");
  let busy = $state("");
  let now = $state(Date.now());

  const open = $derived(shown.filter((each) => !isOver(each)));
  const linked = (source: string): boolean | undefined =>
    $live.status ? $live.status.sources[source]?.state === "connected" : undefined;

  /** The paired sources, asked for after the requests: the document here may be older. */
  async function sourcesFor(requests: readonly JoinRequest[]): Promise<ReadonlySet<string>> {
    if (!requests.length && !shown.length) return new Set();
    return new Set((await session.client.get("/sources")).sources.map((s) => s.id));
  }

  async function read(): Promise<void> {
    try {
      const answer = await session.client.get("/sources/join-requests");
      const paired = await sourcesFor(answer.requests);
      const before = shown;
      shown = follow(before, answer.requests, { ids: paired, linked });
      for (const each of shown) {
        const was = before.find((other) => other.request.id === each.request.id);
        if (each.paired && !was?.paired) onpaired?.(each.request.node.id);
      }
      limitedUntil = answer.limited_until;
      failed = "";
    } catch (cause) {
      failed =
        cause instanceof ApiError && cause.code === "insufficient_scope"
          ? "Only an admin can see who asks to join."
          : `Couldn't read the requests: ${(cause as Error).message}`;
    }
    now = Date.now();
  }

  let reader: ReturnType<typeof repeat> | undefined;
  $effect(() => {
    const waiting = (): boolean => shown.some((each) => !isOver(each) || settling(each));
    reader = repeat(read, () => (waiting() ? WAITING_MS : IDLE_MS));
    return reader.stop;
  });

  // The live channel names a new source that waits before the next reading does
  const pending = $derived(
    Object.entries($live.status?.sources ?? {})
      .filter(([, source]) => source.state === "pending")
      .map(([id]) => id)
      .join(),
  );
  $effect(() => {
    if (pending) reader?.now();
  });

  async function answer(each: Shown, act: () => Promise<unknown>): Promise<void> {
    busy = each.request.id;
    failed = "";
    try {
      await act();
    } catch (cause) {
      // One that ended says so in its own place
      if (!(cause instanceof ApiError && cause.status === 404)) failed = (cause as Error).message;
    }
    busy = "";
    reader?.now();
  }

  const approve = (each: Shown, code: string): Promise<void> =>
    answer(each, async () => {
      const { id } = each.request;
      await session.client.post("/sources/join-requests/{id}/approve", {
        path: { id },
        body: { verification_code: code },
      });
      shown = answered(shown, id, "approved");
    });

  const reject = (each: Shown): Promise<void> =>
    answer(each, async () => {
      await session.client.post("/sources/join-requests/{id}/reject", { path: { id: each.request.id } });
      shown = answered(shown, each.request.id, "rejected");
    });
</script>

<p class="note" role="status">
  {#if open.length}
    {open.length === 1 ? "One computer asks" : `${open.length} computers ask`} to join.
  {:else}
    No computer asks to join. On the other one, open Sources and ask this controller.
  {/if}
</p>

{#each shown as each (each.request.id)}
  {const request = $derived(each.request)}
  <div class="request" role="group" aria-label={`Request of ${request.node.name || "an unnamed computer"}`}>
    <Stranger name={request.node.name} id={request.node.id} platform={request.node.platform} />
    {#if isOver(each)}
      <p role="status">{outcome(each)}</p>
      {#if !settling(each)}
        <button
          type="button"
          class="btn"
          onclick={() => (shown = shown.filter((other) => other.request.id !== request.id))}
        >
          Dismiss
        </button>
      {/if}
    {:else if each.approved}
      <p class="mono" role="status">
        {request.verification_code.slice(0, 3)}
        {request.verification_code.slice(3)}: approved here. Now confirm the code on the other computer.
      </p>
      <button type="button" class="btn" disabled={busy === request.id} onclick={() => void reject(each)}>
        Reject it after all
      </button>
    {:else}
      <CompareCodes
        code={request.verification_code}
        where="the other computer's screen"
        refuse="Reject"
        confirm="The codes match, let it in"
        busy={busy === request.id}
        onrefuse={() => void reject(each)}
        onconfirm={(code) => void approve(each, code)}
      />
      <p class="note">
        {request.confirmed ? "Confirmed on the other computer." : "Not confirmed on the other computer yet."}
        {timeLeft(request.expires, now)}.
      </p>
    {/if}
  </div>
{/each}

{#if limitedUntil}
  <p class="note">
    No more requests are taken until {new Date(limitedUntil * 1000).toLocaleTimeString()}. An invite works at any time.
  </p>
{/if}
{#if failed}<p class="warning" role="alert">{failed}</p>{/if}

<style>
  .request {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
    padding: 10px;
    background: var(--panel-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-row);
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
