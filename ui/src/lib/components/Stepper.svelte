<!-- One of the two buttons beside a slider. Holding it repeats. -->
<script lang="ts">
  interface Props {
    label: string;
    direction: 1 | -1;
    disabled: boolean;
    onstep: () => void;
    /** Around a press, for what must know that an edit is under way. */
    onpointerdown?: (event: PointerEvent) => void;
  }

  let { label, direction, disabled, onstep, onpointerdown }: Props = $props();

  const FIRST_MS = 400;
  const NEXT_MS = 80;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let repeated = false;

  function stop(): void {
    clearTimeout(timer);
  }

  function again(): void {
    repeated = true;
    onstep();
    timer = setTimeout(again, NEXT_MS);
  }

  function press(event: PointerEvent): void {
    if (event.button !== 0 || disabled) return;
    onpointerdown?.(event);
    stop();
    repeated = false;
    timer = setTimeout(again, FIRST_MS);
  }

  // At the end of the range there is nothing left to repeat
  $effect(() => {
    if (disabled) stop();
  });
  $effect(() => stop);
</script>

<!-- Never `disabled`, which could swallow the end of the press that got it there. The click is one step, from a finger, the keyboard and assistive technology alike -->
<button
  type="button"
  class="btn"
  aria-label={label}
  aria-disabled={disabled}
  onpointerdown={press}
  onpointerup={stop}
  onpointercancel={stop}
  onpointerleave={stop}
  oncontextmenu={(event) => event.preventDefault()}
  onclick={(event) => {
    if (repeated && event.detail > 0) repeated = false;
    else if (!disabled) onstep();
  }}
>
  {direction > 0 ? "+" : "−"}
</button>

<style>
  button {
    padding: 4px;
    font-size: 18px;
    line-height: 1;
    touch-action: manipulation;
  }

  button[aria-disabled="true"] {
    opacity: 0.45;
    cursor: default;
  }
</style>
