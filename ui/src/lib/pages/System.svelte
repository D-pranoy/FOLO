<!-- The System section: src/lib/system/. -->
<script lang="ts">
  import type { Scope } from "../access/access";
  import SystemPage from "../system/SystemPage.svelte";
  import type { Session } from "../stores/session";

  interface Props {
    session: Session;
    /** Whether the Advanced switch is on. */
    advanced: boolean;
    /** What the browser's key may do. */
    scope: Scope;
  }

  let { session, scope }: Props = $props();
</script>

<h2 class="section-label">System</h2>
<div class="cards"><SystemPage {session} {scope} /></div>
