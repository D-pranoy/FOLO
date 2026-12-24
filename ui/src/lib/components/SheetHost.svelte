<!-- The page's menu and info sheet, and the long press that shows what a tooltip says. -->
<script lang="ts">
  import { tick } from "svelte";

  import { createPress } from "../gestures/longpress";
  import { closeSheet, sheet, showInfo, type SheetContent } from "../stores/sheets";
  import Sheet from "./Sheet.svelte";

  const press = createPress();
  /** The sheet that was open when the finger or the mouse button went down. */
  let before: SheetContent | null = null;

  function down(event: PointerEvent): void {
    if (event.isPrimary) before = $sheet;
    const target = event.target;
    // A mouse has the tooltip itself, and a menu's own long press comes first
    if (event.pointerType === "mouse" || !(target instanceof Element) || target.closest("[data-long-press]")) {
      press.reset();
      return;
    }
    const titled = target.closest<HTMLElement>("[title]");
    if (!titled) return;
    press.down(event.pointerId, event.clientX, event.clientY, () =>
      showInfo(titled.getAttribute("aria-label") ?? (titled.textContent.trim() || "About this"), titled.title),
    );
  }

  function click(event: MouseEvent): void {
    // A long press opens its menu under the finger: lifting it chooses nothing there
    if ($sheet && $sheet !== before && event.detail !== 0) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    // The click that ends the long press; one from the keyboard has none before it
    if (!press.fired || event.detail === 0) return;
    if (!(event.target instanceof Element) || !event.target.closest("[title]")) return;
    event.preventDefault();
    event.stopPropagation();
  }
</script>

<svelte:window
  onpointerdowncapture={down}
  onpointermove={(event) => press.move(event.pointerId, event.clientX, event.clientY)}
  onpointerup={press.cancel}
  onpointercancel={press.cancel}
  onclickcapture={click}
/>

<Sheet title={$sheet?.title ?? ""} bind:open={() => $sheet !== null, (open) => !open && closeSheet()}>
  {#if $sheet?.text}<p>{$sheet.text}</p>{/if}
  {#each $sheet?.actions ?? [] as action (action.label)}
    <button
      type="button"
      class={["btn", { danger: action.danger }]}
      onclick={async () => {
        closeSheet();
        // Gone before what the action opens, which then has the page's messages
        await tick();
        action.run();
      }}
    >
      {action.label}
    </button>
  {/each}
</Sheet>

<style>
  button {
    width: 100%;
    min-height: 48px;
    text-align: left;
  }
</style>
