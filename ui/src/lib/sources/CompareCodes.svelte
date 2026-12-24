<!--
  The comparison of the two codes, the same on both screens (ADR-0045 D6). It
  gives nothing a head start: refusing comes first, confirming never has the
  focus by itself, and takes no click before the code and the button have been
  in one place for a second (still.ts).
-->
<script lang="ts">
  import { createStill, placeOf } from "./still";

  interface Props {
    /** The 6 digits, as this node made them. */
    code: string;
    /** Where the other screen shows its code. */
    where: string;
    refuse: string;
    confirm: string;
    busy?: boolean;
    onrefuse: () => void;
    /** With the code that was on the screen. */
    onconfirm: (code: string) => void;
  }

  let { code, where, refuse, confirm, busy = false, onrefuse, onconfirm }: Props = $props();

  const LOOK_MS = 100;
  let button = $state<HTMLButtonElement>();
  let ready = $state(false);
  const still = createStill();

  /** Looks where the button is at this moment. */
  const look = (): boolean => (ready = !!button && still(placeOf(button, code), performance.now()));

  $effect(() => {
    look();
    const timer = setInterval(look, LOOK_MS);
    return () => clearInterval(timer);
  });
</script>

<p class="caption">The code, as this computer worked it out</p>
<p class="code mono" role="img" aria-label={`Code ${[...code].join(" ")}`}>
  <span>{code.slice(0, 3)}</span><span>{code.slice(3)}</span>
</p>
<p>
  Is the same code on {where}? Only answer with both screens in view, or on the phone with someone who sees the other
  one.
</p>
<div class="answers">
  <button type="button" class="btn" disabled={busy} onclick={onrefuse}>{refuse}</button>
  <!-- Not \`disabled\`, which would take the keyboard's focus away each time the page moves -->
  <button
    bind:this={button}
    type="button"
    class="btn"
    disabled={busy}
    aria-disabled={!ready}
    onclick={() => look() && onconfirm(code)}
  >
    {confirm}
  </button>
</div>

<style>
  .caption {
    color: var(--muted);
    font-size: 12.5px;
  }

  .code {
    display: flex;
    gap: 0.4em;
    font-size: 34px;
    font-weight: 650;
    letter-spacing: 0.06em;
  }

  .answers {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .answers .btn {
    min-height: 48px;
  }

  .btn[aria-disabled="true"] {
    opacity: 0.45;
    cursor: default;
  }
</style>
