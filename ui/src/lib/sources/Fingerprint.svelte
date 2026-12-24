<!-- A computer by the fingerprint of its key, which it can't choose freely. -->
<script lang="ts">
  import { fingerprint } from "../codes/link";

  let { id }: { id: string } = $props();
</script>

<p>Computer <span class="mono">{fingerprint(id)}</span></p>

<style>
  p {
    overflow-wrap: anywhere;
  }
</style>
