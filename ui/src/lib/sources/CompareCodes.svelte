<!--
  The comparison of the two codes, the same on both screens (ADR-0045 D6). It
  gives nothing a head start: refusing comes first, confirming never has the
  focus by itself, and takes no click before a person can have read the code.
-->
<script lang="ts">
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

  const READ_MS = 1000;
  /** The code that has been on the screen for long enough. */
  let read = $state("");

  $effect(() => {
    const shown = code;
    const timer = setTimeout(() => (read = shown), READ_MS);
    return () => clearTimeout(timer);
  });
</script>

<p class="code mono" role="img" aria-label={`Code ${[...code].join(" ")}`}>
  <span>{code.slice(0, 3)}</span><span>{code.slice(3)}</span>
</p>
<p>
  Is the same code on {where}? Only answer with both screens in view, or on the phone with someone who sees the other
  one.
</p>
<div class="answers">
  <button type="button" class="btn" disabled={busy} onclick={onrefuse}>{refuse}</button>
  <button type="button" class="btn" disabled={busy || read !== code} onclick={() => onconfirm(code)}>{confirm}</button>
</div>

<style>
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
</style>
