<!--
  The Sources section: each source and its inputs, who drives each surface, and
  pairing (an invite on a controller, joining on a source).
-->
<script lang="ts">
  import AdminOnly from "../access/AdminOnly.svelte";
  import type { Scope } from "../access/access";
  import Card from "../components/Card.svelte";
  import type { Session } from "../stores/session";
  import type { Source } from "../stores/source";
  import Ask from "./Ask.svelte";
  import Fingerprint from "./Fingerprint.svelte";
  import Identity from "./Identity.svelte";
  import Ingest from "./Ingest.svelte";
  import type { IngestToken, IssuedToken as Issued } from "./ingest";
  import Invite from "./Invite.svelte";
  import IssuedToken from "./IssuedToken.svelte";
  import Join from "./Join.svelte";
  import Priority from "./Priority.svelte";
  import Requests from "./Requests.svelte";
  import SourceCard from "./SourceCard.svelte";
  import { listed, LOCAL } from "./sources";

  interface Props {
    session: Session;
    /** What this page's key may do. */
    scope: Scope;
  }

  let { session, scope }: Props = $props();
  const admin = $derived(scope === "admin");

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
  let programs = $state.raw<readonly IngestToken[]>([]);
  // Held here and not in its card, which can fold
  let issued = $state.raw<Issued | null>(null);
  const startDrag = (): (() => void) => session.drag();
</script>

{#if issued}
  <IssuedToken {issued} onhide={() => (issued = null)} />
{/if}
{#if $app.info?.role === "controller"}
  <!-- First, so that a source that joins or leaves the list moves no request -->
  <Card title="Requests" key="source-requests">
    {#if admin}<Requests {session} />{:else}<AdminOnly what="Letting a computer join" />{/if}
  </Card>
{/if}

{#each sources as source (source.id)}
  <SourceCard {session} {source} {startDrag} />
{/each}

{#if $app.info?.role === "controller"}
  <Card title="Add a source" key="source-invite">
    {#if admin}<Invite {session} />{:else}<AdminOnly what="Adding a source" />{/if}
  </Card>
  <Card title="This controller" key="source-identity">
    {#if admin}<Identity {session} />{:else}<AdminOnly what="Seeing this controller's key" />{/if}
  </Card>
  <Card title="Priority" key="source-priority">
    <Priority {session} {sources} {programs} />
  </Card>
  <Card title="External ingest tokens" key="source-ingest">
    {#if admin}
      <Ingest {session} local={false} bind:tokens={programs} {issued} onissued={(made) => (issued = made)} />
    {:else}
      <AdminOnly what="Letting a program send light" />
    {/if}
  </Card>
{:else if $app.info?.role === "source"}
  <Card title="Join a controller" key="source-join">
    <p>This computer's fingerprint, as the controller shows it:</p>
    <Fingerprint id={$app.info.id} />
    <Join {session} />
  </Card>
  <Card title="Join without an invite" key="source-ask">
    <p>Ask a controller, and compare a code on both screens.</p>
    <Ask {session} />
  </Card>
  <Card title="Programs on this computer" key="source-ingest">
    <Ingest {session} local={true} bind:tokens={programs} {issued} onissued={(made) => (issued = made)} />
  </Card>
{/if}
