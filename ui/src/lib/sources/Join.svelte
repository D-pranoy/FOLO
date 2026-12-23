<!-- On a source: give it a controller's invite. The node takes it from its own browser only. -->
<script lang="ts">
  import { ApiError } from "../api/client";
  import type { Session } from "../stores/session";

  interface Props {
    session: Session;
  }

  let { session }: Props = $props();

  let code = $state("");
  let busy = $state(false);
  let message = $state("");
  let failed = $state("");

  async function join(): Promise<void> {
    busy = true;
    message = failed = "";
    try {
      const result = await session.client.post("/system/join", { body: { code: code.trim() } });
      const name = result.controller.name || "the controller";
      if (result.state === "connected") {
        code = "";
        message = `Connected to ${name}`;
      } else if (result.state === "connecting") {
        code = "";
        message = `Still trying to reach ${name}`;
      } else {
        failed = `${name} refused the invite: it was used, has expired or isn't known.`;
      }
    } catch (cause) {
      failed =
        cause instanceof ApiError && cause.code === "loopback_only"
          ? "Open this page on the computer that is joining."
          : (cause as Error).message;
    } finally {
      busy = false;
    }
  }
</script>

<p class="note">Create an invite on the controller, then paste its code here.</p>
<textarea rows="4" aria-label="Invite code from the controller" bind:value={code}></textarea>
<button type="button" class="btn start" disabled={busy || !code.trim()} onclick={() => void join()}>Join</button>
{#if busy}<p class="note" role="status">Joining…</p>{/if}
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

  textarea {
    width: 100%;
    padding: 4px 8px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: 12px var(--mono);
    resize: vertical;
  }

  .start {
    align-self: flex-start;
  }
</style>
