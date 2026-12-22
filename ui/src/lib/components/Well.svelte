<!-- A well: inputs, meters and previews sunk into the glass. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    children: Snippet;
  }

  let { children }: Props = $props();
</script>

<div class="well">
  {@render children()}
</div>

<style>
  .well {
    padding: 10px 12px;
    background: var(--well);
    border: 1px solid var(--line);
    border-radius: var(--radius-row);
  }
</style>
