<!-- A button that asks for a second click before it acts. -->
<script lang="ts">
  interface Props {
    label: string;
    /** What it says while waiting for the second click. */
    confirm: string;
    /** When false, one click is enough. */
    needed?: boolean;
    title?: string;
    onconfirm: () => void;
  }

  let { label, confirm, needed = true, title, onconfirm }: Props = $props();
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

<button type="button" class="btn danger" {title} onclick={click} onblur={disarm}>{armed ? confirm : label}</button>
