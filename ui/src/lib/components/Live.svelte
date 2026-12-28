<!-- A text for screen readers alone: said politely, once it has settled. -->
<script lang="ts">
  import { untrack } from "svelte";

  import { createAnnouncer, SETTLE_MS } from "../a11y/announce";

  interface Props {
    text: string;
    /** How long the text must stay before it is said, in ms. */
    delay?: number;
  }

  let { text, delay = SETTLE_MS }: Props = $props();

  let said = $state("");
  const region = untrack(() => createAnnouncer((now) => (said = now), text, delay));
  $effect(() => region.hear(text));
  $effect(() => region.stop);
</script>

<span role="status">{said}</span>

<style>
  span {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
