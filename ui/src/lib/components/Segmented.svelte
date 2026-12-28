<!-- A segmented control: a well whose pressed button is raised. -->
<script lang="ts">
  interface Props {
    /** What the control chooses, for screen readers. */
    label: string;
    options: readonly string[];
    value: string;
  }

  let { label, options, value = $bindable() }: Props = $props();
</script>

<div class="segmented" role="group" aria-label={label}>
  {#each options as option (option)}
    <button type="button" aria-pressed={option === value} onclick={() => (value = option)}>{option}</button>
  {/each}
</div>

<style>
  .segmented {
    display: inline-flex;
    flex-wrap: wrap;
    max-width: 100%;
    gap: 2px;
    padding: 3px;
    background: var(--well);
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
  }

  button {
    min-height: 28px;
    padding: 3px 12px;
    background: none;
    border: 0;
    border-radius: 6px;
    color: var(--muted);
    font: inherit;
    font-size: 13px;
    cursor: pointer;
  }

  button:hover,
  button:active {
    color: var(--text);
  }

  button[aria-pressed="true"] {
    background: var(--panel-3);
    box-shadow: inset 0 0 0 1px var(--line-2);
    color: #fff;
  }
</style>
