<!-- A button that asks for a second click before it acts. -->
<script lang="ts">
  interface Props {
    label: string;
    /** What it says while waiting for the second click. */
    confirm: string;
    /** When false, one click is enough. */
    needed?: boolean;
    title?: string;
    /** What tells it from others of the same label, for screen readers. */
    about?: string;
    onconfirm: () => void;
  }

  let { label, confirm, needed = true, title, about, onconfirm }: Props = $props();
  let armed = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  function disarm(): void {
    clearTimeout(timer);
    armed = false;
  }

  function click(): void {
    if (needed && !armed) {
      armed = true;
      timer = setTimeout(disarm, 3000);
      return;
    }
    disarm();
    onconfirm();
  }

  $effect(() => disarm);
</script>

<button
  type="button"
  class="btn danger"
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
