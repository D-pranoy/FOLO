<!--
  The Sources section: each source and its inputs, who drives each surface, and
  pairing (an invite on a controller, joining on a source).
-->
<script lang="ts">
  import Card from "../components/Card.svelte";
  import type { Session } from "../stores/session";
  import type { Source } from "../stores/source";
  import Ask from "./Ask.svelte";
  import Invite from "./Invite.svelte";
  import Join from "./Join.svelte";
  import Priority from "./Priority.svelte";
  import Requests from "./Requests.svelte";
  import SourceCard from "./SourceCard.svelte";
  import { listed, LOCAL } from "./sources";

  interface Props {
    session: Session;
  }

  let { session }: Props = $props();

  // svelte-ignore state_referenced_locally
  const app = session.app;
  // svelte-ignore state_referenced_locally
  const saved = session.sources;

  // Every source's state and input; without a subscription the node sends none
  $effect(() => session.subscribe("status"));

  // The node's own engine by id, for while the document doesn't list it
  let local = $state.raw<Source | undefined>(undefined);
  $effect(() => {
    void session.client
      .get("/sources/{id}", { path: { id: LOCAL } })
      .then((source) => (local = source))
      // A controller that runs no engine of its own
      .catch(() => undefined);
  });

  const sources = $derived(listed($saved.doc?.sources ?? [], local));
  const startDrag = (): (() => void) => session.drag();
</script>

{#each sources as source (source.id)}
  <SourceCard {session} {source} {startDrag} />
{/each}

{#if $app.info?.role === "controller"}
  <Card title="Requests" key="source-requests">
    <Requests {session} />
  </Card>
  <Card title="Add a source" key="source-invite">
    <Invite {session} />
  </Card>
  <Card title="Priority" key="source-priority">
    <Priority {session} {sources} />
  </Card>
{:else if $app.info?.role === "source"}
  <Card title="Join a controller" key="source-join">
    <Join {session} />
  </Card>
  <Card title="Ask to join" key="source-ask">
    <p>Without an invite: ask a controller, and compare a code on both screens.</p>
    <Ask {session} />
  </Card>
{/if}
