<!-- A segment's colours: each one editable, plus the packs' palettes. -->
<script lang="ts">
  interface Props {
    colors: readonly string[];
    palettes: ReadonlyMap<string, readonly string[]>;
    onchange: (colors: string[]) => void;
  }

  let { colors, palettes, onchange }: Props = $props();

  const MAX = 16;
  const set = (i: number, color: string): void => onchange(colors.map((c, at) => (at === i ? color.toUpperCase() : c)));
</script>

<div class="chips">
  <!-- By position: two chips may hold the same colour -->
  {#each colors as color, i (i)}
    <span class="chip" style:background={color}>
      <input
        type="color"
        aria-label={`Color ${i + 1} of ${colors.length}`}
        value={color.toLowerCase()}
        oninput={(event) => set(i, event.currentTarget.value)}
      />
      {#if colors.length > 1}
        <button
          type="button"
          class="remove"
          aria-label={`Remove color ${i + 1}`}
          onclick={() => onchange(colors.filter((_, at) => at !== i))}
        >
          ×
        </button>
      {/if}
    </span>
  {/each}
  <button
    type="button"
    class="btn"
    aria-label="Add color"
    disabled={colors.length >= MAX}
    onclick={() => onchange([...colors, colors[colors.length - 1] ?? "#FFFFFF"])}
  >
    +
  </button>
</div>
<div class="presets">
  {#each palettes as [name, preset] (name)}
    <button type="button" class="btn" onclick={() => onchange([...preset])}>
      <span class="swatch" style:background={`linear-gradient(90deg, ${[...preset, preset[0]].join(",")})`}></span>
      {name}
    </button>
  {/each}
  <button type="button" class="btn" onclick={() => onchange([...colors].reverse())}>⇄ Reverse</button>
</div>

<style>
  .chips,
  .presets {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .chip {
    position: relative;
    width: 40px;
    height: 40px;
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
  }

  input {
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
  }

  .chip:focus-within {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  /* Always shown: touch has no hover */
  .remove {
    position: absolute;
    top: -7px;
    right: -7px;
    width: 20px;
    height: 20px;
    padding: 0;
    background: var(--glass-solid);
    border: 1px solid var(--line-2);
    border-radius: 50%;
    color: var(--text);
    line-height: 1;
    cursor: pointer;
  }

  .presets button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .swatch {
    width: 22px;
    height: 10px;
    border-radius: 3px;
  }
</style>
