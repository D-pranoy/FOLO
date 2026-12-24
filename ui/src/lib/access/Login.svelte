<!--
  Signing in with a client key or a connect code, when the API answers 401
  (docs/architecture/ui.md#signing-in). The key is held only in the field.
-->
<script lang="ts">
  import Panel from "../components/Panel.svelte";
  import type { Session } from "../stores/session";
  import { loginFailure, pagesElsewhere, readEntry } from "./access";

  interface Props {
    session: Session;
    /** There are edits that will be saved once signed in. */
    unsaved?: boolean;
  }

  let { session, unsaved = false }: Props = $props();

  let text = $state("");
  let shown = $state(false);
  let busy = $state(false);
  let failed = $state("");
  /** Seconds left before the node takes another key from this address. */
  let wait = $state(0);

  const entry = $derived(readEntry(text, location.host));
  const others = $derived(pagesElsewhere(entry.elsewhere, location.hostname));

  $effect(() => {
    if (wait <= 0) return;
    const timer = setTimeout(() => (wait -= 1), 1000);
    return () => clearTimeout(timer);
  });

  async function signIn(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (!entry.key || busy || wait > 0) return;
    busy = true;
    failed = "";
    try {
      await session.client.post("/auth/login", { body: { key: entry.key } });
      text = "";
      if (!(await session.signedIn())) {
        failed =
          "The key is right, but this browser didn't keep the session. Allow cookies for this page and try again.";
      }
    } catch (cause) {
      ({ text: failed, wait } = loginFailure(cause));
    } finally {
      busy = false;
    }
  }
</script>

<Panel title="Sign in">
  <p>This device needs a key to use FOLO.</p>
  {#if unsaved}
    <p class="note" role="status">Your last changes aren't saved yet. They are saved once you sign in.</p>
  {/if}
  <form onsubmit={(event) => void signIn(event)}>
    <label for="client-key">Key or connect code</label>
    <div class="field">
      <!-- Without a name, a form that is sent without the script holds no key -->
      <input
        id="client-key"
        class="mono"
        type={shown ? "text" : "password"}
        bind:value={text}
        autocomplete="current-password"
        autocapitalize="off"
        spellcheck="false"
        aria-describedby="client-key-help"
      />
      <button type="button" class="btn" aria-pressed={shown} onclick={() => (shown = !shown)}>Show</button>
    </div>
    <div aria-live="polite">
      {#if entry.problem}
        <p class="problem">{entry.problem}</p>
      {:else if entry.elsewhere}
        <p class="warning">
          This code is for <bdi>{entry.elsewhere.name || "a controller"}</bdi> at other addresses than this page's.
          {others.length
            ? "Sign in there, or go on only if this is the same controller."
            : "Go on only if this is the same controller."}
        </p>
        <ul>
          {#each others as origin (origin)}
            <li><a href="{origin}/" rel="noreferrer">{origin}</a></li>
          {/each}
        </ul>
      {/if}
    </div>
    <button type="submit" class="btn main" disabled={!entry.key || busy || wait > 0}>
      {wait > 0 ? `Wait ${wait} s` : busy ? "Signing in…" : entry.elsewhere ? "Sign in here anyway" : "Sign in"}
    </button>
  </form>
  {#if failed}<p class="problem" role="alert">{failed}</p>{/if}
  <p class="note" id="client-key-help">
    Make a key on the computer FOLO runs on, or on a device with admin access: System, then Add a device. For recovery,
    <span class="mono">folo token show</span> prints the admin key on that computer.
  </p>
</Panel>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .field {
    display: flex;
    gap: 8px;
  }

  input {
    flex: 1;
    min-width: 0;
    min-height: 48px;
    padding: 8px 10px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font-size: 16px;
  }

  .main {
    min-height: 48px;
  }

  ul {
    margin: 4px 0 0;
    padding-left: 18px;
    overflow-wrap: anywhere;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warning {
    color: var(--warn);
    font-size: 12.5px;
  }

  .problem {
    color: var(--err-text);
    font-size: 12.5px;
  }
</style>
