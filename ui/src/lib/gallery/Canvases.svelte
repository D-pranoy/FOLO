<!-- The canvases with fixed sample data; the drags work, on the samples alone. -->
<script lang="ts">
  import Analyzer from "../canvas/Analyzer.svelte";
  import { staticFeed } from "../canvas/feed";
  import Strip from "../canvas/Strip.svelte";
  import Track from "../canvas/Track.svelte";
  import type { Target } from "../canvas/zonemap";
  import ZoneMap from "../canvas/ZoneMap.svelte";
  import Panel from "../components/Panel.svelte";
  import type { Segment } from "../logic/segment";
  import { newSegment } from "../logic/segments";

  const LEDS = 60;
  const palettes = [
    ["#0033cc", "#4b00ff"],
    ["#ff3399", "#ff00ff"],
    ["#8f00ff", "#4b0082"],
  ];
  const make = (id: string, change: Partial<Segment>): Segment => newSegment([], LEDS, { id, ...change }, palettes);

  let segments = $state.raw<Segment[]>([
    make("low", { name: "Lows", freq_lo: 40, freq_hi: 160, threshold: -55, ceiling: -18, start: 0, end: 23 }),
    make("mid", {
      name: "Mids",
      freq_lo: 300,
      freq_hi: 2400,
      threshold: -62,
      ceiling: -30,
      start: 18,
      end: 41,
      palette: palettes[1] as string[],
    }),
    make("high", {
      name: "Highs",
      freq_lo: 5000,
      freq_hi: 12000,
      threshold: -70,
      ceiling: -42,
      start: 42,
      end: 59,
      palette: palettes[2] as string[],
    }),
  ]);
  let selected = $state<string | null>("mid");
  let made = 0;

  // A spectrum that falls with frequency, with a few humps
  const spectrum = Array.from({ length: 192 }, (_, i) => -30 - i * 0.22 + 14 * Math.sin(i / 9) ** 3);
  const pixels = new Uint8Array(LEDS * 3);
  for (let i = 0; i < LEDS; i++) {
    const [r, g, b] = i < 22 ? [0, 51, 204] : i < 40 ? [255, 51, 153] : [143, 0, 255];
    const level = i % 11 < 8 ? 1 : 0;
    pixels.set([r * level, g * level, b * level], i * 3);
  }
  const feed = staticFeed({ low: [-28, 0.8, -40], mid: [-45, 0.45, -52], high: [-66, 0.1, -68] }, spectrum, pixels);

  const change = (next: Segment): void => {
    segments = segments.map((s) => (s.id === next.id ? next : s));
  };
  const add = (partial: Partial<Segment>): void => {
    const id = `new${++made}`;
    segments = [...segments, newSegment(segments, LEDS, { id, ...partial }, palettes)];
    selected = id;
  };

  const point = (x: number, y: number) => ({ x, y, z: 1 });
  const light = (id: string, name: string, geometry: unknown): Target =>
    ({ id, name, kind: "line", provider: {}, geometry, capabilities: {}, calibration: {} }) as Target;
  let targets = $state.raw<Target[]>([
    light("strip", "TV strip", {
      kind: "line",
      path: [point(-0.8, 1.6), point(0.8, 1.6)],
      count: 60,
      positions: [],
    }),
    light("left", "Left lamp", { kind: "point", position: point(-1.5, 0.4) }),
    light("right", "Right lamp", { kind: "point", position: point(1.5, 0.4) }),
  ]);
  let chosen = $state<string | null>("strip");
</script>

<div class="wide">
  <Panel title="Spectrum">
    <Analyzer
      {segments}
      {selected}
      {feed}
      onselect={(id) => (selected = id)}
      onchange={change}
      oncreate={(box) => add(box)}
    />
  </Panel>
</div>
<div class="wide">
  <Panel title="LEDs">
    <Strip {segments} {selected} ledCount={LEDS} {feed} onselect={(id) => (selected = id)} />
    <Track
      {segments}
      {selected}
      ledCount={LEDS}
      {feed}
      onselect={(id) => (selected = id)}
      onchange={change}
      oncommit={(next) => (segments = next)}
      oncreate={(place, others) => {
        segments = others;
        add(place);
      }}
    />
    <p data-testid="count">{segments.length} segments</p>
  </Panel>
</div>
<Panel title="Room">
  <ZoneMap
    bounds={{ x: 4, y: 4, z: 2.5 }}
    reference={{
      kind: "tv",
      position: point(0, 1.85),
      orientation: { yaw: 0, pitch: 0, roll: 0 },
      size: { width: 1.2, height: 0.7 },
    }}
    {targets}
    selected={chosen}
    onselect={(id) => (chosen = id)}
    onchange={(next) => (targets = targets.map((t) => (t.id === next.id ? next : t)))}
  />
</Panel>

<style>
  .wide {
    grid-column: 1 / -1;
  }
</style>
