<!-- What a change would do, before it is made (ADR-0014). -->
<script lang="ts">
  interface Props {
    summary: string;
    busy?: boolean;
    confirm?: string;
    onconfirm: () => void;
    oncancel: () => void;
  }

  let { summary, busy = false, confirm = "Apply", onconfirm, oncancel }: Props = $props();
</script>

<div
  class="confirm"
  role="alertdialog"
  aria-label="Confirm the change"
  {@attach (element) => element.scrollIntoView({ block: "nearest" })}
>
  <p>{summary}</p>
  <button type="button" class="btn" disabled={busy} onclick={onconfirm}>{confirm}</button>
  <button type="button" class="btn" onclick={oncancel}>Cancel</button>
</div>

<style>
  .confirm {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 10px;
    background: var(--panel-2);
    border: 1px solid var(--warn);
    border-radius: var(--radius-row);
  }

  p {
    flex: 1 1 100%;
  }
</style>
