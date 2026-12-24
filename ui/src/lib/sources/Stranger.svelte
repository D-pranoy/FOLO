<!-- Another computer before it is paired: its own words, and the fingerprint made from its key. -->
<script lang="ts">
  import { fingerprint } from "../codes/link";

  interface Props {
    name: string;
    id: string;
    platform?: string;
  }

  let { name, id, platform = "" }: Props = $props();
</script>

<!-- Isolated: a name could hold characters that turn the text around it -->
<span class="stranger">
  <strong><bdi>{name || "Unnamed"}</bdi></strong>
  <span class="note mono">{fingerprint(id)}</span>
  {#if platform}<span class="note"><bdi>{platform}</bdi></span>{/if}
</span>

<style>
  .stranger {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 10px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
