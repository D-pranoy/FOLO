<!--
  A glass bottom sheet over the dimmed page: modal, so it takes the focus and gives
  it back. Its glass blurs, so never place one inside a panel.
-->
<script lang="ts">
  import type { Snippet } from "svelte";

  import { pulledShut } from "../gestures/pull";
  import { openSheets } from "../stores/sheets";
  import { commitTyped } from "../typing";
  import Toasts from "./Toasts.svelte";

  interface Props {
    title: string;
    open: boolean;
    children: Snippet;
  }

  let { title, open = $bindable(), children }: Props = $props();

  let dialog: HTMLDialogElement | undefined;
  const name = $props.id();
  /** This sheet's place among the open ones, from 1. */
  let depth = $state(0);

  // Before its content goes, however it was closed
  $effect.pre(() => {
    if (!open && dialog) commitTyped(dialog);
  });

  $effect(() => {
    if (!open || !dialog) return;
    const shown = dialog;
    beside = false;
    shown.showModal();
    // The title, so that no field opens the on-screen keyboard
    shown.querySelector("h2")?.focus();
    openSheets.update((n) => (depth = n + 1));
    return () => {
      openSheets.update((n) => n - 1);
      shown.close();
    };
  });

  // A slider dragged out of the sheet ends in a click beside it, which isn't one
  let beside = false;

  let pull: { id: number; y: number; at: number; glass: HTMLElement } | null = null;

  function grab(event: PointerEvent): void {
    if (event.button !== 0 || pull || (event.target as Element).closest("button")) return;
    const head = event.currentTarget as HTMLElement;
    pull = { id: event.pointerId, y: event.clientY, at: event.timeStamp, glass: head.parentElement as HTMLElement };
    head.setPointerCapture(event.pointerId);
  }

  function drag(event: PointerEvent): void {
    if (pull?.id === event.pointerId)
      pull.glass.style.transform = `translateY(${Math.max(0, event.clientY - pull.y)}px)`;
  }

  function release(event: PointerEvent): void {
    if (pull?.id !== event.pointerId) return;
    const { y, at, glass } = pull;
    pull = null;
    glass.style.transform = "";
    if (event.type === "pointerup" && pulledShut(event.clientY - y, event.timeStamp - at, glass.offsetHeight)) {
      open = false;
    }
  }
</script>

<!-- Escape closes it, and so does a press beside it -->
<dialog
  bind:this={dialog}
  aria-labelledby={name}
  onclose={() => (open = false)}
  onpointerdown={(event) => (beside = event.target === dialog)}
  onclick={(event) => {
    if (beside && event.target === dialog) open = false;
  }}
>
  {#if open}
    <div class="glass">
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="head"
        onpointerdown={grab}
        onpointermove={drag}
        onpointerup={release}
        onpointercancel={release}
        onlostpointercapture={release}
      >
        <span class="grip" aria-hidden="true"></span>
        <h2 id={name} tabindex="-1">{title}</h2>
        <button type="button" class="btn" onclick={() => (open = false)}>Close</button>
      </div>
      <div class="body">{@render children()}</div>
    </div>
    <Toasts quiet={$openSheets !== depth} />
  {/if}
</dialog>

<style>
  dialog {
    --dock: 0px;

    position: fixed;
    inset: 0;
    width: 100%;
    max-width: none;
    height: 100%;
    max-height: none;
    padding: 0;
    overflow: hidden;
    background: none;
    border: 0;
    color: var(--text);
  }

  dialog[open] {
    display: flex;
    align-items: flex-end;
    justify-content: center;
  }

  dialog::backdrop {
    background: rgba(6, 4, 14, 0.6);
  }

  .glass {
    display: flex;
    flex-direction: column;
    width: 100%;
    max-height: 85vh;
    max-height: 85dvh;
    background: linear-gradient(var(--glass-over), var(--glass-over)), var(--glass);
    border: 1px solid var(--glass-line);
    border-width: 1px 0 0;
    border-radius: var(--radius) var(--radius) 0 0;
    box-shadow: var(--glass-shadow);
    -webkit-backdrop-filter: var(--glass-blur);
    backdrop-filter: var(--glass-blur);
    /* Once, as it opens */
    animation: rise 200ms ease-out;
  }

  @keyframes rise {
    from {
      transform: translateY(40px);
    }
  }

  .head {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 14px 16px 6px;
    cursor: grab;
    touch-action: none;
  }

  .grip {
    position: absolute;
    top: 6px;
    left: calc(50% - 18px);
    width: 36px;
    height: 4px;
    background: var(--line-hover);
    border-radius: 999px;
  }

  h2 {
    min-width: 0;
    overflow: hidden;
    font-size: 15px;
    font-weight: 650;
    text-overflow: ellipsis;
    white-space: nowrap;
    outline: none;
  }

  .head .btn {
    flex: none;
  }

  .body {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 6px max(16px, env(safe-area-inset-right, 0px)) calc(16px + env(safe-area-inset-bottom, 0px))
      max(16px, env(safe-area-inset-left, 0px));
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  @media (min-width: 600px) {
    .glass {
      width: min(480px, 100% - 32px);
      margin-bottom: 16px;
      border-width: 1px;
      border-radius: var(--radius);
    }
  }
</style>
