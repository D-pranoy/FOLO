<!-- An invite or a connect code to hand over: its QR code, and the link to copy. -->
<script lang="ts">
  import QrCode from "./QrCode.svelte";

  interface Props {
    /** What it is: "Invite for a source", say. */
    label: string;
    code: string;
  }

  let { label, code }: Props = $props();
  let field = $state<HTMLTextAreaElement>();
  let told = $state("");

  async function copy(): Promise<void> {
    try {
      // Only secure pages have the clipboard; a controller on the LAN is plain HTTP
      await navigator.clipboard.writeText(code);
      told = "Copied";
    } catch {
      field?.select();
      told = "Selected: copy it with your keyboard or the menu";
    }
  }

  $effect(() => {
    void code;
    told = "";
  });
</script>

<div class="card">
  <!-- The code may be shown only once, so the link stays whatever happens to its picture -->
  <svelte:boundary>
    <QrCode {label} text={code} />
    {#snippet failed()}<p class="note">There is no QR code for this one. Copy the link.</p>{/snippet}
  </svelte:boundary>
  <textarea bind:this={field} class="mono" aria-label="{label}, as a link" readonly rows="3" value={code}></textarea>
  <button type="button" class="btn" onclick={copy}>Copy link</button>
  <p class="note" aria-live="polite">{told}</p>
  <p class="note">Treat it like a password.</p>
</div>

<style>
  .card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    width: 100%;
  }

  textarea {
    width: 100%;
    padding: 8px 10px;
    background: var(--well);
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    color: var(--text);
    font-size: 12px;
    word-break: break-all;
    resize: vertical;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
