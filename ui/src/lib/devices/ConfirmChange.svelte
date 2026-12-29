<!-- What a change would do, before it is made (ADR-0014). -->
<script lang="ts">
  import { opened } from "../a11y/focus";

  interface Props {
    summary: string;
    busy?: boolean;
    confirm?: string;
    onconfirm: () => void;
    oncancel: () => void;
  }

  let { summary, busy = false, confirm = "Apply", onconfirm, oncancel }: Props = $props();
  const text = $props.id();
</script>

<div
  class="confirm"
  role="alertdialog"
  aria-label="Confirm the change"
  aria-describedby={text}
  tabindex="-1"
  {@attach opened(".cancel", () => oncancel())}
  {@attach (element) => element.scrollIntoView({ block: "nearest" })}
>
  <p id={text}>{summary}</p>
  <button type="button" class="btn" disabled={busy} onclick={onconfirm}>{confirm}</button>
  <button type="button" class="btn cancel" onclick={oncancel}>Cancel</button>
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
