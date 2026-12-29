<!-- The Sources section: src/lib/sources/, and the screen-sync wizard at #/sources/screen/<source>. -->
<script lang="ts">
  import { untrack } from "svelte";

  import { focusLost, pageStart } from "../a11y/focus";
  import type { Scope } from "../access/access";
  import SourcesPage from "../sources/SourcesPage.svelte";
  import type { Session } from "../stores/session";
  import { wizardSource } from "../wizards/screen/screen";
  import ScreenSync from "../wizards/screen/ScreenSync.svelte";

  interface Props {
    session: Session;
    /** Whether the Advanced switch is on. */
    advanced: boolean;
    /** What the browser's key may do. */
    scope: Scope;
  }

  let { session, scope }: Props = $props();
  let syncing = $state(wizardSource(location.hash));

  // Its wizard takes the focus; when that goes, the page starts anew
  let was = untrack(() => syncing);
  $effect(() => {
    if (was !== null && syncing === null && focusLost()) pageStart()?.focus();
    was = syncing;
  });
</script>

<svelte:window onhashchange={() => (syncing = wizardSource(location.hash))} />

<h2 class="section-label">Sources</h2>
{#if syncing !== null}
  {#key syncing}
    <ScreenSync {session} source={syncing} onclose={() => (location.hash = "#/sources")} />
  {/key}
{:else}
  <div class="cards"><SourcesPage {session} {scope} /></div>
{/if}
