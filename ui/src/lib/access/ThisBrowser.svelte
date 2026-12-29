<!-- What this browser may do, and signing out. Not shown to a browser that needs no key. -->
<script lang="ts">
  import type { Session } from "../stores/session";
  import { toast } from "../stores/toasts";
  import { SCOPES, scopeName, type Scope } from "./access";

  interface Props {
    session: Session;
    scope: Scope;
  }

  let { session, scope }: Props = $props();
  let busy = $state(false);

  const may = $derived(SCOPES.find(([name]) => name === scope)?.[2]);

  async function signOut(): Promise<void> {
    busy = true;
    try {
      await session.signOut();
    } catch (cause) {
      toast(`Couldn't sign out: ${(cause as Error).message}`);
    } finally {
      busy = false;
    }
  }
</script>

<p><strong>{scopeName(scope)}</strong> <span class="note">{may}</span></p>
<button type="button" class="btn" disabled={busy} onclick={() => void signOut()}>Sign out</button>

<style>
  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  button {
    align-self: flex-start;
  }
</style>
