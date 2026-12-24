<!-- The first Tab stop: past the header and the sections. Shown while it has focus. -->
<script lang="ts">
  import { pageStart } from "../a11y/focus";
</script>

<!-- A button, since the URL's hash names the section -->
<button type="button" class="btn" onclick={() => pageStart()?.focus()}>Skip to the page</button>

<style>
  button {
    position: fixed;
    top: 8px;
    left: 8px;
    z-index: 30;
    background: var(--glass-solid);
  }

  button:not(:focus) {
    width: 1px;
    height: 1px;
    min-height: 0;
    padding: 0;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
