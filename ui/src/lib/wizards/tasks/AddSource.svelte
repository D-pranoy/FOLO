<!-- Add a source: by invite or by its own request, then its name and the zones it drives. -->
<script lang="ts">
  import CodeCard from "../../codes/CodeCard.svelte";
  import Pill from "../../components/Pill.svelte";
  import Row from "../../components/Row.svelte";
  import Reach from "../../sources/Reach.svelte";
  import Requests from "../../sources/Requests.svelte";
  import { link } from "../../sources/sources";
  import { writeSource } from "../../stores/source";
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
  const EMPTY = { how: "invite", source: "", before: [] as string[], looking: false };
  let draft = $state.raw(wizard.load(DRAFT, EMPTY));
  let problem = $state("");
  let busy = $state(false);
  // Like a password: never kept in the browser
  let invite = $state("");

  const all = $derived($sources.doc?.sources ?? []);
  const source = $derived(all.find((s) => s.id === draft.source));
  const linked = $derived(link($live.status?.sources[draft.source]?.state));

  function keep(change: Partial<typeof draft>): void {
    draft = { ...draft, ...change };
    wizard.store(DRAFT, draft);
  }

  // The one that is new since the wizard began to look, however it joined
  $effect(() => {
    if (!draft.looking || source) return;
    const joined = all.find((s) => !draft.before.includes(s.id));
    if (joined) {
      invite = "";
      keep({ source: joined.id });
    }
  });

  function look(forward: () => void): void {
    // Coming back to this step takes nothing back
    if (source) return forward();
    keep({ looking: true, source: "", before: all.map((s) => s.id) });
    forward();
  }

  async function create(): Promise<void> {
    busy = true;
    problem = "";
    try {
      invite = (await session.client.post("/sources/invites", { body: {} })).code;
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
    if (step === "how") return { primary: { label: "Continue", onclick: () => look(forward) } };
    if (step === "join" && !source) {
      return draft.how === "invite" && !invite
        ? { primary: { label: "Create an invite", onclick: () => void create(), disabled: busy } }
        : {};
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
        <p role="status">{source.name} joined. <Pill label={linked.label} status={linked.status} /></p>
      {:else if draft.how === "invite"}
        {#if invite}
          <CodeCard label="Invite for a source" code={invite} />
          <p role="status">
            On the other computer, open FOLO, then Sources, and paste it under Join a controller. Waiting for it…
          </p>
        {:else}
          <p>The invite is as good as a password for 10 minutes. Send it only to the computer that should join.</p>
        {/if}
      {:else}
        <Requests {session} onpaired={(id) => keep({ source: id })} />
      {/if}
    {:else if !source}
      <p>That source isn't there any more.</p>
    {:else if step === "name"}
      <input
        aria-label="Source name"
        maxlength="64"
        value={source.name}
        onchange={(event) => rename(event.currentTarget.value)}
      />
    {:else}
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
