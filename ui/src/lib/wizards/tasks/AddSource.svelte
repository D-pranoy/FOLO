<!-- Add a source: by invite or by its own request, then its name and the zones it drives. -->
<script lang="ts">
  import { ApiError } from "../../api/client";
  import CodeCard from "../../codes/CodeCard.svelte";
  import { fingerprint } from "../../codes/link";
  import Pill from "../../components/Pill.svelte";
  import Row from "../../components/Row.svelte";
  import Fingerprint from "../../sources/Fingerprint.svelte";
  import Identity from "../../sources/Identity.svelte";
  import Reach from "../../sources/Reach.svelte";
  import Requests from "../../sources/Requests.svelte";
  import { repeat } from "../../sources/requests";
  import { link } from "../../sources/sources";
  import { words } from "../../sources/words";
  import { writeSource } from "../../stores/source";
  import { newcomers, usedBy } from "../joined";
  import type { TaskProps } from "../registry";
  import Task from "../Task.svelte";
  import { ADD_SOURCE } from "../tasks";
  import * as wizard from "../wizard";

  let { session, onclose }: TaskProps = $props();

  // svelte-ignore state_referenced_locally
  const sources = session.sources;
  // svelte-ignore state_referenced_locally
  const live = session.live;

  const DRAFT = "add-source-draft";
  const EMPTY = {
    how: "invite",
    /** The one that joined. */
    source: "",
    // Since when it looks (joined.ts), and for whom: the invite's id, or the source approved here
    looking: false,
    before: [] as string[],
    away: [] as string[],
    invite: "",
    expires: 0,
    approved: "",
  };
  let draft = $state.raw(wizard.load(DRAFT, EMPTY));
  let problem = $state("");
  let busy = $state(false);
  // Like a password: never kept in the browser
  let code = $state("");
  /** The node has the invite no more, and `ids` are its sources after that. */
  let gone = $state.raw<{ early: boolean; ids: readonly string[] } | null>(null);
  /** Paired by a request that wasn't approved here. */
  let others = $state.raw<readonly string[]>([]);

  const all = $derived($sources.doc?.sources ?? []);
  const source = $derived(all.find((s) => s.id === draft.source));
  const now = $derived({
    ids: all.map((s) => s.id),
    linked: (id: string) => $live.status?.sources[id]?.state === "connected",
  });
  /** Those a person has to choose from. */
  const candidates = $derived(
    draft.how === "invite"
      ? gone
        ? newcomers(draft, { ...now, ids: gone.ids })
        : []
      : others.filter((id) => now.ids.includes(id)),
  );
  const linked = $derived(link($live.status?.sources[draft.source]?.state));

  function keep(change: Partial<typeof draft>): void {
    draft = { ...draft, ...change };
    wizard.store(DRAFT, draft);
  }

  // Known ones that lost their link: a new link says that they joined again
  $effect(() => {
    const status = $live.status;
    if (!draft.looking || source || !status) return;
    const left = draft.before.filter((id) => !now.linked(id) && !draft.away.includes(id));
    if (left.length) keep({ away: [...draft.away, ...left] });
  });

  // The one that answered this invite or this request, and no other
  $effect(() => {
    // One that was taken is never swapped for another by itself: a person has compared
    // its fingerprint. If the document doesn't have it yet, it only has to be waited for
    if (!draft.looking || draft.source) return;
    const joined =
      draft.how === "invite"
        ? usedBy(!!gone?.early, draft, { ...now, ids: gone?.ids ?? [] })
        : newcomers(draft, now).find((id) => id === draft.approved);
    if (joined) take(joined);
  });

  function take(id: string): void {
    code = "";
    keep({ source: id });
    if (!source) void refresh();
  }

  /** Reads the documents anew, also while the live channel, which tells of changes, is down. */
  const refresh = (): Promise<void> => session.run(() => Promise.resolve()).catch(() => undefined);

  /** It was another one: go on looking, for a new invite or request. */
  function another(): void {
    look();
    others = [];
  }

  // Whether the invite was used is the node's to say. It uses one up right
  // before it lists the source, so its sources count from the second look on
  const waiting = $derived(draft.how === "invite" && !source ? draft.invite : "");
  $effect(() => {
    const id = waiting;
    if (!id) return;
    let missed = 0;
    async function check(): Promise<void> {
      const open = await session.client.get("/sources/invites");
      missed = open.some((each) => each.id === id) ? 0 : missed + 1;
      // The node gives an invite back when its source couldn't be saved
      if (!missed && id === waiting) gone = null;
      if (missed < 2) return;
      const { sources: listed } = await session.client.get("/sources");
      // One whose time was over anyway may not have been used at all
      const early = gone?.early ?? Date.now() / 1000 < draft.expires - 10;
      if (id === waiting) gone = { early, ids: listed.map((s) => s.id) };
      // Taken, and the documents couldn't be read then
      if (gone?.ids.includes(draft.source) && !source) await refresh();
    }
    // Without an answer it goes on waiting
    return repeat(
      () => check().catch(() => undefined),
      () => 2000,
    ).stop;
  });

  // The code goes with the invite, whether the node says so or its time is over
  let timeUp = $state(false);
  $effect(() => {
    const left = draft.expires * 1000 - Date.now();
    timeUp = left <= 0;
    if (left <= 0) return;
    const timer = setTimeout(() => (timeUp = true), left);
    return () => clearTimeout(timer);
  });
  $effect(() => {
    if (gone || timeUp) code = "";
  });

  function look(): void {
    code = "";
    gone = null;
    keep({ looking: true, source: "", before: now.ids, away: [], invite: "", expires: 0, approved: "" });
  }

  function start(forward: () => void): void {
    // Coming back to this step takes nothing back, nor forgets an open invite
    if (!source && !draft.invite) look();
    forward();
  }

  async function cancel(id: string): Promise<void> {
    try {
      await session.client.delete("/sources/invites/{id}", { path: { id } });
    } catch (cause) {
      if (!(cause instanceof ApiError && cause.status === 404)) throw cause;
    }
  }

  async function create(): Promise<void> {
    busy = true;
    problem = "";
    try {
      // One that still works would be a way in that nobody waits for
      if (draft.invite && !gone) await cancel(draft.invite);
      const made = await session.client.post("/sources/invites", { body: {} });
      // Only what comes after this invite can have used it
      look();
      keep({ invite: made.id, expires: made.expires });
      code = made.code;
    } catch (cause) {
      problem = `Couldn't create an invite: ${(cause as Error).message}`;
    }
    busy = false;
  }

  function rename(name: string): void {
    if (source && name.trim()) writeSource(session, source, (s) => (s.name = name.trim()));
  }

  const WAYS = [
    ["invite", "With an invite", "Copy a link from here to the other computer. It works once, for 10 minutes."],
    ["request", "By asking", "The other computer asks this controller, and you compare a code on both screens."],
  ] as const;
</script>

<Task
  task="add-source"
  steps={ADD_SOURCE}
  {problem}
  onfinish={() => keep(EMPTY)}
  {onclose}
  answers={(step, forward) => {
    if (step === "how") return { primary: { label: "Continue", onclick: () => start(forward) } };
    if (step === "join" && !source) {
      return draft.how === "invite" && !code
        ? {
            primary: {
              label: draft.invite ? "Create a new invite" : "Create an invite",
              onclick: () => void create(),
              disabled: busy,
            },
          }
        : {};
    }
    if (step === "join") {
      return {
        primary: { label: "Continue", onclick: () => forward() },
        secondary: { label: "It is another computer", onclick: another },
      };
    }
    return { primary: { label: step === "zones" ? "Finish" : "Continue", onclick: () => forward() } };
  }}
>
  {#snippet children(step)}
    {#if step === "how"}
      <p>A source is another computer whose sound or screen drives the lights here. Install FOLO on it first.</p>
      {#each WAYS as [how, name, about] (how)}
        <Row selected={draft.how === how} onclick={() => keep({ how })}>
          <span class="choice"><strong>{name}</strong><span class="note">{about}</span></span>
        </Row>
      {/each}
    {:else if step === "join"}
      {#if source}
        <p role="status">{words(source.name)} joined. <Pill label={linked.label} status={linked.status} /></p>
        <p>Check that the other computer shows this fingerprint, under Sources or in its setup:</p>
        <Fingerprint id={source.id} />
        <p class="note">If it shows another one, a different computer joined. Unpair that one in Sources.</p>
      {:else if draft.how === "invite"}
        {#if code}
          <CodeCard label="Invite for a source" {code} />
          <p role="status">
            On the other computer, open FOLO, then Sources, and paste it under Join a controller. Waiting for it…
          </p>
        {:else if draft.invite && !busy && (gone || timeUp)}
          <p role="status">
            {gone?.early
              ? "The invite was used or cancelled. Its source shows up here once it is paired."
              : "The invite's time is over."}
          </p>
        {:else if draft.invite && !busy}
          <p role="status">
            The invite you made works until {new Date(draft.expires * 1000).toLocaleTimeString()}, and this page waits
            for it. Its code isn't shown again. A new invite ends this one.
          </p>
        {:else}
          <p>The invite is as good as a password for 10 minutes. Send it only to the computer that should join.</p>
        {/if}
      {:else}
        <Requests
          {session}
          onapproving={(id) => keep({ approved: id })}
          onpaired={(id) => (id === draft.approved ? take(id) : (others = [...new Set([...others, id])]))}
        />
        <!-- Below the requests, which nothing may move -->
        <Identity {session} />
      {/if}
      {#if !source && candidates.length}
        <p role="status">Which computer did you add? Compare the fingerprint with the one it shows.</p>
        {#each candidates as id (id)}
          <Row onclick={() => take(id)}>
            <span class="choice">
              <strong><bdi>{words(all.find((s) => s.id === id)?.name ?? "")}</bdi></strong>
              <span class="note mono">{fingerprint(id)}</span>
            </span>
          </Row>
        {/each}
      {/if}
    {:else if !source}
      <p>That source isn't there any more.</p>
    {:else if step === "name"}
      <Fingerprint id={source.id} />
      <input
        aria-label="Source name"
        maxlength="64"
        value={source.name}
        onchange={(event) => rename(event.currentTarget.value)}
      />
    {:else}
      <Fingerprint id={source.id} />
      <Reach {session} source={source.id} />
    {/if}
  {/snippet}
</Task>

<style>
  .choice {
    display: flex;
    flex-direction: column;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  input {
    min-height: 48px;
    padding: 4px 10px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }
</style>
