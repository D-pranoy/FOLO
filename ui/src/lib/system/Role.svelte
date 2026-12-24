<!--
  Switching roles (ADR-0056): a controller joins another one, handing its own
  sources over first when asked to; a source leaves its controller. The node
  takes both from its own browser only, and starts over afterwards.
-->
<script lang="ts">
  import CodePaste from "../codes/CodePaste.svelte";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import type { Session } from "../stores/session";
  import { moved, ownSources, switchFailure, type HandedOver } from "./roles";

  interface Props {
    session: Session;
  }

  let { session }: Props = $props();

  // svelte-ignore state_referenced_locally
  const app = session.app;
  // svelte-ignore state_referenced_locally
  const saved = session.sources;

  let invite = $state.raw<{ code: string; name: string } | null>(null);
  let results = $state.raw<readonly HandedOver[]>([]);
  let busy = $state("");
  let message = $state("");
  let failed = $state("");

  const role = $derived($app.info?.role);
  // A name of its own keeps its type inside the handlers below
  const to = $derived(invite);
  const own = $derived(ownSources($saved.doc?.sources ?? []));

  async function act(what: string, work: () => Promise<void>): Promise<void> {
    busy = what;
    message = failed = "";
    try {
      await work();
    } catch (cause) {
      failed = switchFailure(cause);
    } finally {
      busy = "";
    }
  }

  function handOver(code: string): Promise<void> {
    return act("Handing the sources over…", async () => {
      const answer = await session.client.post("/sources/handover", { body: { code }, timeoutMs: 25_000 });
      results = answer.sources;
    });
  }

  function become(code: string, name: string): Promise<void> {
    return act(`Joining ${name}…`, async () => {
      // Unsaved edits are saved first: they stay with this node
      const answer = await session.run((client) =>
        client.post("/system/join", { body: { code, become_source: true }, timeoutMs: 20_000 }),
      );
      if (answer.state === "connected") {
        invite = null;
        message = `Joined ${name}. This node starts over as its source.`;
      } else {
        failed = `${name} refused the invite: it was used, has expired or isn't known. Nothing has changed.`;
      }
    });
  }

  function leave(): Promise<void> {
    return act("Leaving…", async () => {
      await session.client.post("/system/leave", { body: {} });
      message = "This node starts over as a controller.";
    });
  }
</script>

{#if role === "controller"}
  <p class="note">
    This node can become a source of another controller. Its zones, scenes and devices are kept, but nothing here drives
    the lights until it leaves again, and this page then opens on this computer only.
  </p>
  {#if !to}
    <p class="note">
      Create an invite on the other controller, with one use for this node{own.length
        ? ` and one for each of its ${own.length} source${own.length === 1 ? "" : "s"}`
        : ""}.
    </p>
    <CodePaste
      kind="join"
      action="Continue"
      oncode={(code) => {
        if (code.kind === "join") invite = { code: code.code, name: code.name };
        results = [];
      }}
    />
  {:else}
    {#if own.length || results.length}
      <p>
        {#if own.length}
          {own.length} source{own.length === 1 ? " belongs" : "s belong"} to this controller: {own
            .map((s) => s.name)
            .join(", ")}. Without it, they have nobody to send to.
        {:else}
          All sources have moved.
        {/if}
      </p>
      {#if results.length}
        <ul>
          {#each results as result (result.id)}<li>{moved(result)}</li>{/each}
        </ul>
      {/if}
      {#if own.length && !busy}
        <div class="start">
          <button type="button" class="btn" onclick={() => void handOver(to.code)}>Move them to {to.name}</button>
        </div>
      {/if}
    {/if}
    {#if !busy}
      <div class="actions">
        <ConfirmButton
          label="Become a source of {to.name}"
          confirm="Stop driving the lights?"
          onconfirm={() => void become(to.code, to.name)}
        />
        <button type="button" class="btn" onclick={() => (invite = null)}>Cancel</button>
      </div>
    {/if}
  {/if}
{:else if role === "source"}
  <p class="note">
    Leaving makes this node a controller, with the zones, scenes and devices it had as one. Remove it from the other
    controller too.
  </p>
  {#if !busy}
    <div class="start">
      <ConfirmButton label="Leave controller" confirm="Leave now?" onconfirm={() => void leave()} />
    </div>
  {/if}
{/if}
{#if busy}<p class="note" role="status">{busy}</p>{/if}
{#if message}<p class="note" role="status">{message}</p>{/if}
{#if failed}<p class="warning" role="alert">{failed}</p>{/if}

<style>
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

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  ul {
    margin: 0;
    padding-left: 18px;
    font-size: 12.5px;
  }
</style>
