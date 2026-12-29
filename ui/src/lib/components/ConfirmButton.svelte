<!-- A button that asks for a second click before it acts. -->
<script lang="ts">
  import Live from "./Live.svelte";

  interface Props {
    label: string;
    /** What it says while waiting for the second click. */
    confirm: string;
    /** When false, one click is enough. */
    needed?: boolean;
    /** Whether it takes something away, which its colour says. */
    danger?: boolean;
    disabled?: boolean;
    /** How long after the first click the second one counts, in ms, where a double-click must not do. */
    pause?: number;
    title?: string;
    /** What tells it from others of the same label, for screen readers. */
    about?: string;
    onconfirm: () => void;
  }

  let {
    label,
    confirm,
    needed = true,
    danger = true,
    disabled = false,
    pause = 0,
    title,
    about,
    onconfirm,
  }: Props = $props();
  let armed = $state(false);
  let armedAt = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function disarm(): void {
    clearTimeout(timer);
    armed = false;
  }

  function click(event: MouseEvent): void {
    if (needed && !armed) {
      armed = true;
      armedAt = performance.now();
      // By keyboard (no click count) it waits as long as it has focus
      if (event.detail || document.activeElement !== event.currentTarget) timer = setTimeout(disarm, 3000);
      return;
    }
    if (needed && performance.now() - armedAt < pause) return;
    disarm();
    onconfirm();
  }

  function key(event: KeyboardEvent): void {
    // Held down, Enter would arm and confirm in one go
    if (event.key === "Enter" && event.repeat) event.preventDefault();
    if (event.key !== "Escape" || !armed) return;
    event.preventDefault();
    disarm();
  }

  $effect(() => disarm);
</script>

<button
  type="button"
  class={["btn", { danger }]}
  {disabled}
  {title}
  aria-label={about ? `${armed ? confirm : label} ${about}` : undefined}
  onclick={click}
  onkeydown={key}
  onblur={disarm}
>
  <span class={{ off: armed }}>{label}</span>
  <span class={{ off: !armed }}>{confirm}</span>
</button>
<Live text={armed ? `Press again: ${confirm}` : ""} delay={100} />

<style>
  button {
    display: inline-grid;
    place-items: center;
  }

  span {
    grid-area: 1 / 1;
  }

  /* Hidden from sight and from screen readers, but still taking its width */
  .off {
    visibility: hidden;
  }
</style>
