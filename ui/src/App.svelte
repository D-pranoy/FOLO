<!-- The page the node serves. The sections arrive with RB-11's later steps. -->
<script lang="ts">
  import { reduceTransparency, setReduceTransparency } from "./lib/appearance";
  import Panel from "./lib/components/Panel.svelte";
  import Switch from "./lib/components/Switch.svelte";

  let reduce = $state(reduceTransparency());
</script>

<main>
  <Panel title="FOLO">
    <p>This interface is being built. It can't control the lights yet.</p>
    <p><a href="./gallery.html">Component gallery</a></p>
    <Switch label="Reduce transparency" bind:checked={reduce} onchange={setReduceTransparency} />
  </Panel>
</main>

<style>
  main {
    max-width: 480px;
    margin: 0 auto;
    padding: 40px 20px;
  }
</style>
