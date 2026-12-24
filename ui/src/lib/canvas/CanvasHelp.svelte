<!-- A canvas's keys, shown while the keyboard is on it, and what they changed, for screen readers. -->
<script lang="ts">
  import Live from "../components/Live.svelte";
  import type { Editing } from "./editing.svelte";

  interface Props {
    /** The canvas is described by this id and, for what the keys move, by it with `-now`. */
    id: string;
    /** The item and the part the keys move. */
    now: string;
    /** What the keys do while they edit. */
    hint: string;
    editing: Editing;
    said: string;
    /** Under the canvas, where it is too low to cover. */
    below?: boolean;
  }

  let { id, now, hint, editing, said, below = false }: Props = $props();

  // Without the focus it says what Tab leads to, since that is when it is read
  const text = $derived(
    editing.waiting
      ? "Enter starts editing with the keys. Until then the arrow and Page keys scroll the page."
      : `${hint} Escape ends editing.`,
  );
</script>

<p {id} class={["hint", { shown: editing.shown, below }]}>{text}</p>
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
