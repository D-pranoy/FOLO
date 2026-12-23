<!-- Download the documents and the library, or replace them with a backup's. -->
<script lang="ts">
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import type { Session } from "../stores/session";
  import { toast } from "../stores/toasts";
  import { backupName, MAX_RESTORE_BYTES, restoreError } from "./system";

  interface Props {
    session: Session;
  }

  let { session }: Props = $props();

  let file = $state.raw<File | null>(null);
  let busy = $state(false);
  let failed = $state("");
  let done = $state("");
  let picker = $state<HTMLInputElement>();

  async function download(): Promise<void> {
    busy = true;
    failed = done = "";
    try {
      // The types call a zip a string; the client answers a Blob
      const blob = (await session.client.get("/system/backup", { timeoutMs: 0 })) as unknown as Blob;
      const link = document.createElement("a");
      link.href = URL.createObjectURL(blob);
      link.download = backupName(new Date());
      link.click();
      // Not at once: a browser may not have read it yet
      setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
      done = `Saved ${link.download}`;
    } catch (cause) {
      failed = `Couldn't make a backup: ${(cause as Error).message}`;
    } finally {
      busy = false;
    }
  }

  async function restore(chosen: File): Promise<void> {
    failed = done = "";
    if (chosen.size > MAX_RESTORE_BYTES) {
      failed = "That file is larger than the 256 MB a restore takes.";
      return;
    }
    busy = true;
    try {
      // Unsaved edits are replaced with everything else, so none are sent first
      await session.run(
        (client) => client.post("/system/restore", { body: chosen, timeoutMs: 0 }),
        ["zones", "show", "providers", "sources"],
      );
      done = "Restored";
      // Nothing stays chosen, so a second press can't restore it again
      file = null;
      if (picker) picker.value = "";
      toast("Restored from the backup");
    } catch (cause) {
      failed = `Nothing was restored. ${restoreError(cause)}`;
    } finally {
      busy = false;
    }
  }
</script>

<p class="note">
  A backup holds zones, scenes, providers, sources and the installed packs. It leaves out passwords, pairing keys,
  client keys and node.toml.
</p>
<button type="button" class="btn start" disabled={busy} onclick={() => void download()}>Download backup</button>

<label class="pick">
  <span class="note">Restore from a backup file</span>
  <input
    type="file"
    bind:this={picker}
    accept=".zip,application/zip"
    disabled={busy}
    onchange={(event) => {
      file = event.currentTarget.files?.[0] ?? null;
      failed = done = "";
    }}
  />
</label>
{#if file && !busy}
  <p class="warning">
    Restoring replaces your zones, scenes, providers, sources and packs with those in {file.name}.
  </p>
  <div class="start">
    <ConfirmButton label="Restore" confirm="Replace all?" onconfirm={() => file && void restore(file)} />
  </div>
{/if}
{#if busy}<p class="note" role="status">Working…</p>{/if}
{#if done}<p class="note" role="status">{done}</p>{/if}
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

  .pick {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  input {
    min-height: 40px;
    font: inherit;
    color: var(--muted);
  }

  .start {
    align-self: flex-start;
  }
</style>
