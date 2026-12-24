<!-- A button that asks for a second click before it acts. -->
<script lang="ts">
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

  function click(): void {
    if (needed && !armed) {
      armed = true;
      armedAt = performance.now();
      timer = setTimeout(disarm, 3000);
      return;
    }
    if (needed && performance.now() - armedAt < pause) return;
    disarm();
    onconfirm();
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
  onblur={disarm}
>
  <span class={{ off: armed }}>{label}</span>
  <span class={{ off: !armed }}>{confirm}</span>
</button>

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
