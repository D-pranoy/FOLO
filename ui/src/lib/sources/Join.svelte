<!-- On a source: give it a controller's invite. The node takes it from its own browser only. -->
<script lang="ts">
  import { ApiError } from "../api/client";
  import CodePaste from "../codes/CodePaste.svelte";
  import type { Session } from "../stores/session";

  interface Props {
    session: Session;
  }

  let { session }: Props = $props();

  // A code that was taken is cleared from the field
  let taken = $state(0);
  let busy = $state(false);
  let message = $state("");
  let failed = $state("");

  async function join(code: string): Promise<void> {
    busy = true;
    message = failed = "";
    try {
      const result = await session.client.post("/system/join", { body: { code } });
      const name = result.controller.name || "the controller";
      if (result.state === "connected") {
        taken++;
        message = `Connected to ${name}`;
      } else if (result.state === "connecting") {
        taken++;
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
{#key taken}
  <CodePaste kind="join" action="Join" {busy} oncode={(code) => code.kind === "join" && void join(code.code)} />
{/key}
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
</style>
