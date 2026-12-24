<!--
  On a controller: the sources that ask to join without an invite. An admin
  compares the code and lets one in, or rejects it (ADR-0045).
-->
<script lang="ts">
  import { ApiError } from "../api/client";
  import type { Session } from "../stores/session";
  import CompareCodes from "./CompareCodes.svelte";
  import { follow, isOver, outcome, repeat, settling, timeLeft, type Shown } from "./requests";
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
  // svelte-ignore state_referenced_locally
  const sources = session.sources;

  let shown = $state.raw<Shown[]>([]);
  let limitedUntil = $state<number | undefined>(undefined);
  let failed = $state("");
  let busy = $state("");
  let now = $state(Date.now());

  const open = $derived(shown.filter((each) => !isOver(each)));
  const inList = (source: string): boolean => !!$sources.doc?.sources.some((s) => s.id === source);
  /** Whether its source is paired now; one that was before has to have linked again. */
  const paired = ({ request: { node }, known }: Shown): boolean =>
    inList(node.id) && (!known || $live.status?.sources[node.id]?.state === "connected");

  async function read(): Promise<void> {
    try {
      const answer = await session.client.get("/sources/join-requests");
      shown = follow(shown, answer.requests, inList);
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

  // Each source once, whichever tells of it first
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- only read by the effect that fills it
  const told = new Set<string>();
  $effect(() => {
    for (const each of shown) {
      const { id, node, approved } = each.request;
      if (!isOver(each) || !approved || each.rejected || told.has(id) || !paired(each)) continue;
      told.add(id);
      onpaired?.(node.id);
    }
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
    answer(each, () =>
      session.client.post("/sources/join-requests/{id}/approve", {
        path: { id: each.request.id },
        body: { verification_code: code },
      }),
    );

  const reject = (each: Shown): Promise<void> =>
    answer(each, async () => {
      await session.client.post("/sources/join-requests/{id}/reject", { path: { id: each.request.id } });
      shown = shown.map((other) => (other.request.id === each.request.id ? { ...other, rejected: true } : other));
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
      <p role="status">{outcome(each, paired(each))}</p>
      {#if !settling(each)}
        <button
          type="button"
          class="btn"
          onclick={() => (shown = shown.filter((other) => other.request.id !== request.id))}
        >
          Dismiss
        </button>
      {/if}
    {:else if request.approved}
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
