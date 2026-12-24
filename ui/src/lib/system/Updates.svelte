<!-- The update table of this node and its sources, their approval, and the update policy. -->
<script lang="ts">
  import { ApiError } from "../api/client";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import Pill from "../components/Pill.svelte";
  import Row from "../components/Row.svelte";
  import Switch from "../components/Switch.svelte";
  import type { Session } from "../stores/session";
  import { toast } from "../stores/toasts";
  import {
    approvable,
    busy,
    byHand,
    forAll,
    lastChecked,
    pill,
    refusedMessage,
    shownUpdates,
    type NodeUpdate,
    type UpdatePolicy,
  } from "./updates";

  interface Props {
    session: Session;
  }

  let { session }: Props = $props();

  // svelte-ignore state_referenced_locally
  const app = session.app;
  // svelte-ignore state_referenced_locally
  const sources = session.sources;
  let rows = $state.raw<readonly NodeUpdate[]>([]);
  /** None on a source, whose controller decides. */
  let policy = $state.raw<UpdatePolicy | null>(null);
  let failed = $state("");
  let working = $state(false);

  async function read(): Promise<void> {
    try {
      rows = (await session.client.get("/updates")).nodes;
      failed = "";
    } catch (cause) {
      failed = (cause as Error).message;
    }
  }

  async function readPolicy(): Promise<void> {
    try {
      policy = await session.client.get("/updates/policy");
    } catch (cause) {
      if (!(cause instanceof ApiError && cause.code === "not_a_controller")) {
        failed = (cause as Error).message;
      }
    }
  }

  const active = $derived(busy(rows));

  $effect(() => {
    void readPolicy();
  });

  $effect(() => {
    void read();
    const timer = setInterval(() => void read(), active ? 1000 : 5000);
    return () => clearInterval(timer);
  });

  async function act(what: string, action: () => Promise<unknown>): Promise<void> {
    working = true;
    try {
      await action();
    } catch (cause) {
      toast(`Couldn't ${what}: ${(cause as Error).message}`);
    } finally {
      working = false;
    }
    await read();
  }

  const check = () => act("check", () => session.client.post("/updates/check"));

  const approve = (row: NodeUpdate) =>
    act("approve the update", () =>
      session.client.post("/updates/{node}/approve", {
        path: { node: row.node },
        body: { version: row.available },
      }),
    );

  /** What was on the screen: a node whose update has changed since is refused. */
  const approveAll = () => {
    const updates = shownUpdates(offered);
    return act("approve the updates", async () => {
      const { refused } = await session.client.post("/updates/approve", { body: { updates } });
      if (refused.length) toast(refusedMessage(refused.length));
    });
  };

  const skip = (row: NodeUpdate) =>
    act("skip the update", () => session.client.post("/updates/{node}/skip", { path: { node: row.node } }));

  async function savePolicy(change: Partial<UpdatePolicy>): Promise<void> {
    if (!policy) return;
    const body = { ...policy, ...change };
    await act("save the update settings", async () => {
      policy = await session.client.put("/updates/policy", { body });
    });
    // Also after a refusal: the fields show what the node has
    await readPolicy();
  }

  const saveWindow = (change: Partial<UpdatePolicy["window"]>) =>
    policy ? savePolicy({ window: { ...policy.window, ...change } }) : undefined;

  function name(row: NodeUpdate): string {
    if (row.node === $app.info?.id) return "This node";
    return $sources.doc?.sources.find((source) => source.id === row.node)?.name || row.node;
  }

  const offered = $derived(forAll(rows, policy));
</script>

{#each rows as row (row.node)}
  <Row>
    <div class="node">
      <div class="text">
        <div>
          {name(row)}
          <span class="note">{row.current || "version not known"}{row.available ? ` → ${row.available}` : ""}</span>
          {#if row.release_url}
            <a href={row.release_url} target="_blank" rel="noreferrer">What's new</a>
          {/if}
        </div>
        {#if row.message}<p class="note message">{row.message}</p>{/if}
        {#if byHand(row)}<p class="note">{byHand(row)}</p>{/if}
      </div>
      <Pill {...pill(row)} />
      {#if approvable(row, policy)}
        <ConfirmButton
          label="Update"
          confirm="Lights stop briefly. Update?"
          about={name(row)}
          onconfirm={() => void approve(row)}
        />
      {/if}
      {#if policy && row.available && !row.skipped && row.state !== "installing"}
        <button
          type="button"
          class="btn"
          disabled={working}
          aria-label={`${row.approved ? "Cancel the update of" : "Skip this version on"} ${name(row)}`}
          onclick={() => void skip(row)}
        >
          {row.approved ? "Cancel" : "Skip"}
        </button>
      {/if}
    </div>
  </Row>
{/each}
{#if failed}<p class="note" role="alert">Couldn't read the updates: {failed}</p>{/if}

<div class="actions">
  <button type="button" class="btn" disabled={working} onclick={() => void check()}>Check now</button>
  {#if offered.length > 1}
    <ConfirmButton
      label={`Update all ${offered.length}`}
      confirm="Lights stop briefly. Update all?"
      onconfirm={() => void approveAll()}
    />
  {/if}
  <span class="note">{lastChecked(rows[0])}</span>
</div>

{#if policy}
  <label class="field">
    <span class="note">When an update is found</span>
    <select
      value={policy.mode}
      disabled={working}
      onchange={(event) => void savePolicy({ mode: event.currentTarget.value as UpdatePolicy["mode"] })}
    >
      <option value="notify">Only show it</option>
      <option value="approve">Ask me first</option>
      <option value="automatic">Install small fixes by itself, ask for the rest</option>
    </select>
  </label>
  <label class="field">
    <span class="note">Versions</span>
    <select
      value={policy.channel}
      disabled={working}
      onchange={(event) => void savePolicy({ channel: event.currentTarget.value as UpdatePolicy["channel"] })}
    >
      <option value="stable">Stable</option>
      <option value="beta">Beta, with new features early</option>
    </select>
  </label>
  <Switch
    label="Install only at a set time of day"
    checked={policy.window.enabled}
    onchange={(enabled) => void saveWindow({ enabled })}
  />
  {#if policy.window.enabled}
    <div class="actions">
      <label class="field">
        <span class="note">From</span>
        <input
          type="time"
          value={policy.window.start}
          disabled={working}
          onchange={(event) => void saveWindow({ start: event.currentTarget.value })}
        />
      </label>
      <label class="field">
        <span class="note">To</span>
        <input
          type="time"
          value={policy.window.end}
          disabled={working}
          onchange={(event) => void saveWindow({ end: event.currentTarget.value })}
        />
      </label>
      <label class="field">
        <span class="note">Time zone, empty for this node's</span>
        <input
          type="text"
          value={policy.window.time_zone}
          placeholder="Europe/Paris"
          maxlength="64"
          disabled={working}
          onchange={(event) => void saveWindow({ time_zone: event.currentTarget.value.trim() })}
        />
      </label>
    </div>
  {/if}
{/if}

<style>
  .note {
    margin: 0;
    color: var(--muted);
    font-size: 12.5px;
    overflow-wrap: anywhere;
  }

  .message {
    white-space: pre-line;
  }

  /* On a phone the state and the buttons go below the text */
  .node {
    display: flex;
    flex: 1;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    min-width: 0;
  }

  .text {
    flex: 1 1 240px;
    min-width: 0;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 14px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  input,
  select {
    min-height: 40px;
    max-width: 100%;
    padding: 4px 8px;
    background: var(--glass-solid);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  a {
    color: inherit;
    font-size: 12.5px;
  }
</style>
