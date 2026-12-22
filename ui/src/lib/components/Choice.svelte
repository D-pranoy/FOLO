<!-- One of a few values as buttons, each with a label and a longer name. -->
<script lang="ts" generics="T extends string | number">
  interface Props {
    /** What is chosen, for screen readers. */
    label: string;
    options: readonly (readonly [value: T, text: string, title?: string])[];
    value: T;
    onchange: (value: T) => void;
  }

  let { label, options, value, onchange }: Props = $props();
</script>

<div role="group" aria-label={label}>
  {#each options as [option, text, title] (option)}
    <button type="button" class="btn" {title} aria-pressed={option === value} onclick={() => onchange(option)}>
      {text}
    </button>
  {/each}
</div>

<style>
  div {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  button[aria-pressed="true"] {
    background: color-mix(in srgb, var(--seg) 28%, transparent);
    border-color: var(--seg);
  }
</style>
