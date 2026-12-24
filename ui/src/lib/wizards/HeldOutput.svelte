<!--
  Says that the lights are off until the photosensitivity warning is answered
  (ADR-0049 D8). `onreview` opens the warning, where it isn't open already.
-->
<script lang="ts">
  import type { FlashWarning } from "../api/types";

  interface Props {
    warning: FlashWarning;
    onreview?: () => void;
  }

  let { warning, onreview }: Props = $props();
</script>

{#if !warning.answered && (warning.held || onreview)}
  <div class="held" role="status">
    <span>
      {warning.held
        ? "Light output is off until the photosensitivity warning is answered."
        : "The photosensitivity warning isn't answered yet."}
    </span>
    {#if onreview}<button type="button" class="btn" onclick={onreview}>Read the warning</button>{/if}
  </div>
{/if}

<style>
  .held {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 14px;
    padding: 10px 14px;
    background: var(--panel);
    border: 1px solid var(--warn);
    border-radius: var(--radius);
    color: var(--warn);
  }

  button {
    margin-left: auto;
  }
</style>
