<!--
  On a controller: the sources that ask to join without an invite. An admin
  compares the code and lets one in, or rejects it (ADR-0045).
-->
<script lang="ts">
  import { ApiError } from "../api/client";
  import { holdFocus } from "../a11y/focus";
  import { fingerprint } from "../codes/link";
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
  import Fingerprint from "./Fingerprint.svelte";
  import Steady from "./Steady.svelte";
  import Stranger from "./Stranger.svelte";

  interface Props {
    session: Session;
    /** A source was paired: its node id. */
    onpaired?: (id: string) => void;
    /** A person here says that the codes match: the source's node id, before the node has the answer. */
    onapproving?: (id: string) => void;
  }

  let { session, onpaired, onapproving }: Props = $props();

  const WAITING_MS = 2000;
  const IDLE_MS = 5000;

  // svelte-ignore state_referenced_locally
  const live = session.live;

  let shown = $state.raw<Shown[]>([]);
  let limitedUntil = $state<number | undefined>(undefined);
  /** Why the list couldn't be read; the next reading clears it. */
  let unread = $state("");
  /** Why an answer wasn't taken, by request; only the next answer to it clears it. */
  let refused = $state.raw<Readonly<Record<string, string>>>({});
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
      unread = "";
    } catch (cause) {
      unread =
        cause instanceof ApiError && cause.code === "insufficient_scope"
          ? "Only an admin can see who asks to join."
          : `Couldn't read the requests: ${(cause as Error).message}`;
    }
    now = Date.now();
  }

  let reader: ReturnType<typeof repeat> | undefined;
  $effect(() => {
    const waiting = (): boolean => shown.some((each) => !isOver(each) || settling(each));
    // With nothing to wait for, the live channel is enough
    const rests = (): boolean => told && !pending && !unread && !limitedUntil;
    reader = repeat(read, () => (waiting() ? WAITING_MS : rests() ? null : IDLE_MS));
    return reader.stop;
  });

  // The live channel names a new source that waits before the next reading does
  const pending = $derived(
    Object.entries($live.status?.sources ?? {})
      .filter(([, source]) => source.state === "pending")
      .map(([id]) => id)
      .join(),
  );
  /** The node tells of its sources, so also of a new one that waits. */
  const told = $derived($live.state === "online" && !!$live.status?.sources);
  $effect(() => {
    // Without the channel it goes on asking by itself
    if (pending || !told) reader?.now();
  });

  async function answer(each: Shown, what: string, act: () => Promise<unknown>): Promise<void> {
    const rescue = holdFocus();
    const { id } = each.request;
    busy = id;
    refused = { ...refused, [id]: "" };
    try {
      await act();
    } catch (cause) {
      // One that ended says so in its own place
      if (!(cause instanceof ApiError && cause.status === 404)) {
        refused = { ...refused, [id]: `${what}: ${(cause as Error).message}. The request is still open.` };
      }
    }
    busy = "";
    reader?.now();
    void rescue(() => row(each));
  }

  const uid = $props.id();
  /** Its place in the list, which the buttons that were pressed go from. */
  const row = (each: Shown): HTMLElement | null => document.getElementById(`${uid}-${each.request.id}`);

  function dismiss(each: Shown): void {
    const rescue = holdFocus();
    const at = shown.indexOf(each);
    shown = shown.filter((other) => other !== each);
    const next = shown[Math.min(at, shown.length - 1)];
    void rescue(() => (next ? row(next) : document.getElementById(uid)));
  }

  const approve = (each: Shown, code: string): Promise<void> =>
    answer(each, "Couldn't approve it", async () => {
      const { id } = each.request;
      onapproving?.(each.request.node.id);
      await session.client.post("/sources/join-requests/{id}/approve", {
        path: { id },
        body: { verification_code: code },
      });
      shown = answered(shown, id, "approved");
    });

  const reject = (each: Shown): Promise<void> =>
    answer(each, "Couldn't reject it", async () => {
      await session.client.post("/sources/join-requests/{id}/reject", { path: { id: each.request.id } });
      shown = answered(shown, each.request.id, "rejected");
    });
</script>

<!-- Nothing that changes by itself goes above the requests: they stay where they are -->
{#each shown as each (each.request.id)}
  {const request = $derived(each.request)}
  <Steady id={`${uid}-${request.id}`} label={`Request of computer ${fingerprint(request.node.id)}`}>
    <Fingerprint id={request.node.id} />
    {#if isOver(each)}
      <p role="status">{outcome(each)}</p>
      {#if !settling(each)}
        <button type="button" class="btn" onclick={() => dismiss(each)}> Dismiss </button>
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
    {#if !isOver(each) && refused[request.id]}<p class="warning" role="alert">{refused[request.id]}</p>{/if}
    <Stranger name={request.node.name} platform={request.node.platform} />
  </Steady>
{/each}

<p class="note" role="status" id={uid} tabindex="-1">
  {#if open.length}
    {open.length === 1 ? "One computer asks" : `${open.length} computers ask`} to join.
  {:else}
    No computer asks to join. On the other one, open Sources and ask this controller.
  {/if}
</p>

{#if limitedUntil}
  <p class="note">
    No more requests are taken until {new Date(limitedUntil * 1000).toLocaleTimeString()}. An invite works at any time.
  </p>
{/if}
{#if unread}<p class="warning" role="alert">{unread}</p>{/if}

<style>
  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warning {
    color: var(--warn);
    font-size: 12.5px;
  }
</style>
