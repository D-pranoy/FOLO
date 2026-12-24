<!-- The Sources section: src/lib/sources/. -->
<script lang="ts">
  import SourcesPage from "../sources/SourcesPage.svelte";
  import type { Session } from "../stores/session";

  interface Props {
    session: Session;
    /** Whether the Advanced switch is on. */
    advanced: boolean;
  }

  let { session }: Props = $props();
</script>

<h2 class="section-label">Sources</h2>
<div class="cards"><SourcesPage {session} /></div>
