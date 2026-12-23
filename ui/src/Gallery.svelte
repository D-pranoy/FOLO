<!-- Every surface and component with fixed sample data: what screenshots are taken of. -->
<script lang="ts">
  import { reduceTransparency, setReduceTransparency } from "./lib/appearance";
  import Panel from "./lib/components/Panel.svelte";
  import Pill from "./lib/components/Pill.svelte";
  import Row from "./lib/components/Row.svelte";
  import Segmented from "./lib/components/Segmented.svelte";
  import Switch from "./lib/components/Switch.svelte";
  import Well from "./lib/components/Well.svelte";
  import Canvases from "./lib/gallery/Canvases.svelte";

  const segments = [
    { name: "Lows", meta: "30–250 Hz · LEDs 0–19", color: "#0033cc" },
    { name: "Mids", meta: "250–3000 Hz · LEDs 20–39", color: "#ff3399" },
    { name: "Highs", meta: "3–10 kHz · LEDs 40–59", color: "#8f00ff" },
  ];
  const swatches = ["#0033cc", "#000080", "#4b00ff", "#ff3399", "#ff00ff", "#800080", "#8f00ff", "#4b0082"];
  const text = ["--text", "--muted", "--err-text", "--faint"];

  let reduce = $state(reduceTransparency());
  let selected = $state("Mids");
  let reactive = $state("Auto");
  let solo = $state(true);
</script>

<header>
  <h1>Component gallery</h1>
  <Switch label="Reduce transparency" bind:checked={reduce} onchange={setReduceTransparency} />
</header>

<main>
  <Panel title="Rows">
    {#each segments as segment (segment.name)}
      <Row selected={selected === segment.name} accent={segment.color} onclick={() => (selected = segment.name)}>
        <span class="swatch" style:background={segment.color}></span>
        <span>
          <span class="name">{segment.name}</span>
          <span class="meta mono">{segment.meta}</span>
        </span>
      </Row>
    {/each}
    <Row><span>A row that isn't a button</span></Row>
  </Panel>

  <Panel title="Wells and raised controls">
    <Segmented label="Audio reactive" options={["On", "Auto", "Off"]} bind:value={reactive} />
    <Well>
      <span class="section-label">Readout</span>
      <p class="mono">128.0 BPM · 30 fps</p>
    </Well>
    <Switch label="Solo" bind:checked={solo} />
  </Panel>

  <Panel title="Pills">
    <div class="wrap">
      <Pill label="Hyperion" status="ok" />
      <Pill label="Source degraded" status="warn" />
      <Pill label="Bridge unreachable" status="err" />
      <Pill label="Off" />
      <Pill label="A label too long for its pill is cut short with an ellipsis" status="ok" />
    </div>
  </Panel>

  <Panel title="Text and colour">
    {#each text as name (name)}
      <p style:color="var({name})"><span class="mono">{name}</span> Fear of lights out</p>
    {/each}
    <span class="section-label">Deep Night</span>
    <div class="wrap">
      {#each swatches as color (color)}
        <span class="swatch" style:background={color} title={color}></span>
      {/each}
    </div>
  </Panel>

  <Canvases />
</main>

<style>
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 24px;
    padding: 12px 20px 0;
  }

  h1 {
    font-size: 17px;
    font-weight: 650;
  }

  main {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr));
    align-items: start;
    gap: 16px;
    max-width: 1960px;
    margin: 0 auto;
    padding: 16px 20px 40px;
  }

  .wrap {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .swatch {
    display: inline-block;
    flex: none;
    width: 30px;
    height: 30px;
    border: 1px solid var(--line-hover);
    border-radius: 8px;
  }

  .name {
    display: block;
  }

  .meta {
    display: block;
    color: var(--muted);
    font-size: 12px;
  }
</style>
