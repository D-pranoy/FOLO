<!-- The message at the foot of the page; level 2 glass, so it doesn't blur. -->
<script lang="ts">
  import { dismiss, toasts } from "../stores/toasts";
</script>

<div class="place" role="status">
  {#if $toasts}
    <div class="toast">
      <span>{$toasts.message}</span>
      {#if $toasts.action}
        <button
          type="button"
          class="btn"
          onclick={() => {
            const action = $toasts.action;
            dismiss();
            action?.run();
          }}
        >
          {$toasts.action.label}
        </button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .place {
    position: fixed;
    inset: auto 0 calc(16px + env(safe-area-inset-bottom, 0px));
    z-index: 20;
    display: flex;
    justify-content: center;
    padding: 0 16px;
    pointer-events: none;
  }

  .toast {
    display: flex;
    align-items: center;
    gap: 14px;
    max-width: 560px;
    padding: 8px 10px 8px 16px;
    background: var(--glass-solid);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-row);
    box-shadow: var(--glass-shadow);
    pointer-events: auto;
  }
</style>
