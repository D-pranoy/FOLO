<!-- A canvas's keys, shown while the keyboard is on it, and what they changed, for screen readers. -->
<script lang="ts">
  import Live from "../components/Live.svelte";

  interface Props {
    /** The canvas is described by this id and, for what the keys move, by it with `-now`. */
    id: string;
    /** The item and the part the keys move. */
    now: string;
    hint: string;
    shown: boolean;
    said: string;
    /** Under the canvas, where it is too low to cover. */
    below?: boolean;
  }

  let { id, now, hint, shown, said, below = false }: Props = $props();
</script>

<p {id} class={["hint", { shown, below }]}>{hint}</p>
<!-- Read with the canvas, never said by itself -->
<span id={`${id}-now`} hidden>{now}</span>
<Live text={said} delay={300} />

<style>
  .hint {
    position: absolute;
    bottom: 28px;
    left: 6px;
    z-index: 2;
    max-width: calc(100% - 12px);
    padding: 4px 8px;
    background: var(--glass-solid);
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    color: var(--text);
    font-size: 12px;
    pointer-events: none;
  }

  .hint:not(.shown) {
    width: 1px;
    height: 1px;
    padding: 0;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .below {
    top: calc(100% + 4px);
    bottom: auto;
  }
</style>
