<!--
  A field to paste a code into, showing what it holds before it is used. The
  browser scans no QR codes: the camera needs a secure page, and a controller on
  the LAN is plain HTTP.
-->
<script lang="ts">
  import { fingerprint, parseCode, type Code } from "./link";

  interface Props {
    /** The kind of code wanted here. */
    kind: Code["kind"];
    /** What the button that uses the code says. */
    action: string;
    busy?: boolean;
    oncode: (code: Code) => void;
  }

  let { kind, action, busy = false, oncode }: Props = $props();
  let text = $state("");

  const read = $derived.by((): { code?: Code; problem?: string } => {
    if (!text.trim()) return {};
    try {
      const code = parseCode(text);
      if (code.kind === kind) return { code };
      return {
        problem:
          kind === "join"
            ? "This is a connect code. A source needs an invite, which starts with folo://join."
            : "This is a source invite. A device needs a connect code, which starts with folo://connect.",
      };
    } catch (cause) {
      return { problem: cause instanceof Error ? cause.message : String(cause) };
    }
  });

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    if (read.code) oncode(read.code);
  }
</script>

<form onsubmit={submit}>
  <label>
    <span>{kind === "join" ? "Invite link" : "Connect code"}</span>
    <textarea
      class="mono"
      bind:value={text}
      rows="3"
      placeholder="folo://{kind}?…"
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"></textarea>
  </label>
  <div aria-live="polite">
    {#if read.problem}
      <p class="problem">{read.problem}</p>
    {:else if read.code}
      <p>
        <strong>{read.code.name}</strong>
        <span class="mono">{fingerprint(read.code.controllerId)}</span>
      </p>
      <p class="note">{read.code.addresses.join(", ")}</p>
    {/if}
  </div>
  <button type="submit" class="btn" disabled={!read.code || busy}>{action}</button>
</form>

<style>
  form,
  label {
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 100%;
  }

  textarea {
    width: 100%;
    padding: 8px 10px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font-size: 12px;
    word-break: break-all;
    resize: vertical;
  }

  button {
    min-height: 48px;
  }

  .problem {
    color: var(--err-text);
    font-size: 12.5px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
    word-break: break-all;
  }
</style>
