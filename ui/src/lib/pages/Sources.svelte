<!-- The Sources section: src/lib/sources/, and the screen-sync wizard at #/sources/screen/<source>. -->
<script lang="ts">
  import SourcesPage from "../sources/SourcesPage.svelte";
  import type { Session } from "../stores/session";
  import { wizardSource } from "../wizards/screen/screen";
  import ScreenSync from "../wizards/screen/ScreenSync.svelte";

  interface Props {
    session: Session;
    /** Whether the Advanced switch is on. */
    advanced: boolean;
  }

  let { session }: Props = $props();
  let syncing = $state(wizardSource(location.hash));
</script>

<svelte:window onhashchange={() => (syncing = wizardSource(location.hash))} />

<h2 class="section-label">Sources</h2>
{#if syncing !== null}
  {#key syncing}
    <ScreenSync {session} source={syncing} onclose={() => (location.hash = "#/sources")} />
  {/key}
{:else}
  <SourcesPage {session} />
{/if}
