<!-- The message at the foot of the page; level 2 glass, so it doesn't blur. -->
<script lang="ts">
  import { rescueFocus } from "../a11y/focus";
  import { undoKey } from "../a11y/shortcuts";
  import { act, hold, letGo, toasts, undo } from "../stores/toasts";

  /** Quiet while a sheet covers this one and shows the messages itself. */
  let { quiet = false }: { quiet?: boolean } = $props();

  // What had focus before the message, which takes its button away once used
  let before: HTMLElement | null = null;
  let place: HTMLElement;

  // Shown elsewhere from here on, or gone with its sheet: no pointer leaves it then
  $effect(() => {
    if (!quiet) return letGo;
  });

  function used(): void {
    act();
    void rescueFocus(() => before);
  }

  function key(event: KeyboardEvent): void {
    if (!quiet && undoKey(event) && undo()) {
      event.preventDefault();
      void rescueFocus(() => before);
    }
  }
</script>

<svelte:window onkeydown={key} />

<div class="place" role="status" bind:this={place}>
  {#if $toasts && !quiet}
    <!-- Reading it or reaching for its button stops its clock -->
    <div
      class="toast"
      role="group"
      onpointerenter={hold}
      onpointerleave={() => place.contains(document.activeElement) || letGo()}
      onfocusin={(event) => {
        const from = event.relatedTarget;
        if (from instanceof HTMLElement && !place.contains(from)) before = from;
        hold();
      }}
      onfocusout={(event) => event.currentTarget.matches(":hover") || letGo()}
    >
      <span>{$toasts.message}</span>
      {#if $toasts.action}
        <button type="button" class="btn" onclick={used}>{$toasts.action.label}</button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .place {
    position: fixed;
    inset: auto 0 calc(16px + max(var(--dock, 0px), env(safe-area-inset-bottom, 0px)));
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
