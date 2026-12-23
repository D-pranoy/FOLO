<!-- Everything about the selected segment (parity checklist §7). -->
<script lang="ts">
  import { dbBase, DB_MAX, DB_MIN } from "../canvas/analyzer";
  import type { Feed } from "../canvas/feed";
  import { accentOf, fmtHz, rgba } from "../canvas/paint";
  import type { StartDrag } from "../canvas/pointer";
  import Choice from "../components/Choice.svelte";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import RangeField from "../components/RangeField.svelte";
  import Switch from "../components/Switch.svelte";
  import { enforce, switchTrigger } from "../logic/limits";
  import { rangeOf, type ParamsSchema } from "../logic/params";
  import type { Segment } from "../logic/segment";
  import { BANDS } from "../logic/segments";
  import { setBar, setSpan, setText } from "../render/bars";
  import PaletteEditor from "./PaletteEditor.svelte";

  interface Props {
    segment: Segment;
    ledCount: number;
    schema: ParamsSchema | undefined;
    palettes: ReadonlyMap<string, readonly string[]>;
    feed: Feed;
    startDrag: StartDrag;
    onchange: (segment: Segment) => void;
    onduplicate: () => void;
    ondelete: () => void;
  }

  let { segment, ledCount, schema, palettes, feed, startDrag, onchange, onduplicate, ondelete }: Props = $props();

  const TRIGGERS = [
    ["level", "Level", "Lights when the band is louder than the threshold"],
    ["hits", "Hits", "Lights on sudden peaks above the band’s recent average"],
    ["beat", "Beat", "Flashes on the beat of the music"],
  ] as const;
  const TRIGGER_HELP: Record<Segment["trigger"], string> = {
    level: "Lights when the band is louder than the threshold. Best for meters and steady glows.",
    hits: "Lights on sudden peaks above the band’s average over the last second, so it adapts to every song and volume. Best for fast flicker.",
    beat: "Flashes on the beats found in the music, as bright as the band is loud: below the threshold a beat stays dark. Best for strobes, wipes and pulses in time.",
  };
  const EVERY = [
    [0.5, "½ beat", "Twice a beat"],
    [1, "1 beat", "Every beat"],
    [2, "2 beats", "Every other beat: the first and third of the bar"],
    [4, "1 bar", "Once a bar, on its first beat"],
  ] as const;
  const MODES = [
    ["fill", "Fill", "Lights up along the segment like a level meter."],
    ["pulse", "Pulse", "The whole segment brightens with the level."],
    ["spectrum", "Spectrum", "Each LED follows its own slice of the frequency range."],
    ["shift", "Color shift", "The level picks the color from the palette."],
    ["scroll", "Scroll", "The color of the moment streams away from the start and fades out along the trail."],
    [
      "drops",
      "Drops",
      "Every hit drops a ripple at a random spot. Speed 0 keeps it a still spot; release sets how long it lasts.",
    ],
    [
      "scan",
      "Scan",
      "An eye bounces between the ends, moving faster the louder it gets. Idle glow keeps it visible when quiet.",
    ],
    [
      "wipe",
      "Wipe",
      "Every hit sweeps the next palette color across, turning around each time. Under 100% size a bar travels instead.",
    ],
    ["flow", "Flow", "Palette blobs drift along on their own, pushed faster and brighter by the music."],
    [
      "fire",
      "Fire",
      "Flames rise from the start, reaching higher the louder it gets. Colors go from cool (first) to hot (last).",
    ],
  ] as const;
  const DIRECTIONS = [
    ["forward", "→ Forward", "From the first LED to the last"],
    ["reverse", "← Reverse", "From the last LED to the first"],
    ["center", "↔ Center", "From the middle outwards"],
    ["edges", "→← Edges", "From both ends to the middle"],
  ] as const;
  const SIZE_LABEL: Partial<Record<Segment["mode"], string>> = {
    scroll: "Trail",
    drops: "Drop size",
    scan: "Eye size",
    wipe: "Bar size",
    flow: "Blob size",
  };
  const MOVING: ReadonlySet<Segment["mode"]> = new Set(["scroll", "drops", "scan", "wipe", "flow", "fire"]);

  const hz = { min: 10, max: 24000 };
  const limits = (key: string, min: number, max: number) => rangeOf(schema, key, { min, max }, segment.trigger);
  const threshold = $derived(limits("threshold", -120, 39));
  const ceiling = $derived(limits("ceiling", -119, 40));
  const hits = $derived(segment.trigger === "hits");

  function set<K extends keyof Segment>(key: K, value: Segment[K]): void {
    const next = { ...segment, [key]: value };
    enforce(next, key, ledCount);
    onchange(next);
  }

  function band(lo: number, hi: number): void {
    const next = { ...segment, freq_lo: lo, freq_hi: hi };
    enforce(next, null, ledCount);
    onchange(next);
  }

  function trigger(value: Segment["trigger"]): void {
    const next = { ...segment };
    switchTrigger(next, value, feed.levels()[segment.id]?.[2] ?? -60, ledCount);
    onchange(next);
  }

  // The meters move outside component state, 30 times a second
  let zone: HTMLElement;
  let raw: HTMLElement;
  let low: HTMLElement;
  let high: HTMLElement;
  let out: HTMLElement;
  let text: HTMLElement;

  function meters(): void {
    const level = feed.levels()[segment.id];
    const at = (db: number): number => (db - DB_MIN) / (DB_MAX - DB_MIN);
    const base = dbBase(segment, feed.levels());
    const from = at(base + segment.threshold);
    const to = at(base + segment.ceiling);
    setSpan(zone, from, to - from);
    setSpan(low, from);
    setSpan(high, to);
    setBar(raw, level ? at(level[0] ?? DB_MIN) : 0);
    setBar(out, level?.[1] ?? 0);
    setText(text, level ? `${(level[0] ?? 0).toFixed(1)} dB | ${Math.round((level[1] ?? 0) * 100)}% out` : "– | –");
  }
  $effect(() => feed.watch(meters));
  $effect(() => {
    void segment;
    meters();
  });
</script>

<div class="inspector" style:--seg={rgba(accentOf(segment.palette), 1)}>
  <div class="head">
    <input
      type="text"
      maxlength="40"
      aria-label="Segment name"
      value={segment.name}
      oninput={(event) => {
        // A blank field is left alone while typing; leaving it names the segment
        const name = event.currentTarget.value;
        if (name.trim()) onchange({ ...segment, name });
      }}
      onchange={(event) => {
        const name = event.currentTarget.value.trim() || "Segment";
        event.currentTarget.value = name;
        onchange({ ...segment, name });
      }}
    />
    <button
      type="button"
      class="btn solo"
      aria-pressed={segment.solo}
      title="Solo: only soloed segments light up"
      onclick={() => onchange({ ...segment, solo: !segment.solo })}
    >
      Solo
    </button>
    <Switch label="On" checked={segment.enabled} onchange={(enabled) => onchange({ ...segment, enabled })} />
  </div>

  <section>
    <h3 class="section-label">Reacts to</h3>
    <div class="bands" role="group" aria-label="Frequency band presets">
      {#each BANDS as [name, lo, hi] (name)}
        <button
          type="button"
          class="btn"
          title={`${fmtHz(lo)} – ${fmtHz(hi)}`}
          aria-pressed={Math.abs(segment.freq_lo - lo) < 0.5 && Math.abs(segment.freq_hi - hi) < 0.5}
          onclick={() => band(lo, hi)}
        >
          {name}
        </button>
      {/each}
    </div>
    <RangeField
      label="Low"
      unit="Hz"
      log
      digits={1}
      step={1}
      {...hz}
      value={segment.freq_lo}
      {startDrag}
      onchange={(v) => set("freq_lo", v)}
    />
    <RangeField
      label="High"
      unit="Hz"
      log
      digits={1}
      step={1}
      {...hz}
      value={segment.freq_hi}
      {startDrag}
      onchange={(v) => set("freq_hi", v)}
    />
    <Choice label="Trigger" options={TRIGGERS} value={segment.trigger} onchange={trigger} />
    <p class="note">{TRIGGER_HELP[segment.trigger]}</p>
    {#if segment.trigger === "beat"}
      <span class="note">Flash every</span>
      <Choice label="Flash every" options={EVERY} value={segment.beats} onchange={(v) => set("beats", v)} />
    {/if}
    <RangeField
      label={hits ? "Above avg" : "Threshold"}
      unit="dB"
      digits={1}
      step={0.5}
      {...threshold}
      value={segment.threshold}
      {startDrag}
      onchange={(v) => set("threshold", v)}
    />
    <RangeField
      label="Full at"
      unit="dB"
      digits={1}
      step={0.5}
      {...ceiling}
      value={segment.ceiling}
      {startDrag}
      onchange={(v) => set("ceiling", v)}
    />
    <div class="meter" role="img" aria-label="Band level against threshold and full brightness">
      <i class="zone" bind:this={zone}></i>
      <i class="raw" bind:this={raw}></i>
      <span class="mark" bind:this={low}></span>
      <span class="mark full" bind:this={high}></span>
    </div>
    <div class="meter out" role="img" aria-label="Segment output"><i bind:this={out}></i></div>
    <p class="note mono" bind:this={text}></p>
  </section>

  <section>
    <h3 class="section-label">Response</h3>
    <RangeField
      label="Gain"
      unit="×"
      digits={2}
      step={0.05}
      {...limits("gain", 0.1, 8)}
      value={segment.gain}
      {startDrag}
      onchange={(v) => set("gain", v)}
    />
    <RangeField
      label="Curve"
      digits={2}
      step={0.05}
      {...limits("curve", 0.2, 5)}
      value={segment.curve}
      {startDrag}
      onchange={(v) => set("curve", v)}
    />
    <RangeField
      label="Attack"
      unit="ms"
      step={1}
      {...limits("attack", 0, 2000)}
      value={segment.attack}
      {startDrag}
      onchange={(v) => set("attack", v)}
    />
    <RangeField
      label="Release"
      unit="ms"
      step={10}
      {...limits("release", 0, 5000)}
      value={segment.release}
      {startDrag}
      onchange={(v) => set("release", v)}
    />
    <RangeField
      label="Idle glow"
      unit="%"
      scale={100}
      step={0.01}
      {...limits("floor", 0, 1)}
      value={segment.floor}
      {startDrag}
      onchange={(v) => set("floor", v)}
    />
  </section>

  <section>
    <h3 class="section-label">LEDs</h3>
    <RangeField
      label="First LED"
      step={1}
      min={0}
      max={ledCount - 1}
      value={segment.start}
      {startDrag}
      onchange={(v) => set("start", v)}
    />
    <RangeField
      label="Last LED"
      step={1}
      min={0}
      max={ledCount - 1}
      value={segment.end}
      {startDrag}
      onchange={(v) => set("end", v)}
    />
    <p class="note">{segment.end - segment.start + 1} of {ledCount} LEDs</p>
    <Choice label="Mode" options={MODES} value={segment.mode} onchange={(v) => set("mode", v)} />
    <p class="note">{MODES.find(([mode]) => mode === segment.mode)?.[2]}</p>
    <Choice label="Direction" options={DIRECTIONS} value={segment.direction} onchange={(v) => set("direction", v)} />
    {#if segment.mode === "fill"}
      <Switch label="Peak hold marker" checked={segment.peak} onchange={(v) => set("peak", v)} />
    {/if}
    {#if MOVING.has(segment.mode)}
      <RangeField
        label="Speed"
        unit="LED/s"
        power={2.5}
        step={1}
        {...limits("speed", 0, 2000)}
        value={segment.speed}
        {startDrag}
        onchange={(v) => set("speed", v)}
      />
    {/if}
    {#if SIZE_LABEL[segment.mode]}
      <RangeField
        label={SIZE_LABEL[segment.mode] ?? "Size"}
        unit="%"
        step={1}
        {...limits("width", 1, 100)}
        value={segment.width}
        {startDrag}
        onchange={(v) => set("width", v)}
      />
    {/if}
  </section>

  <section>
    <h3 class="section-label">Colors</h3>
    <PaletteEditor colors={segment.palette} {palettes} onchange={(v) => set("palette", v)} />
  </section>

  <div class="foot">
    <button type="button" class="btn" title="Ctrl/⌘+D" onclick={onduplicate}>Duplicate</button>
    <ConfirmButton label="Delete" confirm="Confirm delete" onconfirm={ondelete} />
  </div>
</div>

<style>
  .inspector,
  section {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .inspector {
    gap: 18px;
  }

  .head,
  .foot,
  .bands {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .foot {
    justify-content: space-between;
  }

  input[type="text"] {
    flex: 1;
    min-width: 0;
    min-height: 40px;
    padding: 4px 10px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
    font-size: 16px;
    font-weight: 600;
  }

  .solo[aria-pressed="true"] {
    background: var(--warn);
    border-color: transparent;
    color: #1a1000;
  }

  .bands button[aria-pressed="true"] {
    border-color: var(--seg);
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .meter {
    position: relative;
    height: 14px;
    overflow: hidden;
    background: var(--well);
    border-radius: 4px;
  }

  .out {
    height: 6px;
  }

  /* Every part spans the track and moves by transform, which skips layout */
  .meter i,
  .mark {
    position: absolute;
    inset: 0;
    transform: scaleX(0);
    transform-origin: left;
  }

  .zone {
    background: color-mix(in srgb, var(--seg) 24%, transparent);
  }

  .raw {
    background: color-mix(in srgb, var(--text) 45%, transparent);
  }

  .out i {
    background: var(--seg);
  }

  .mark {
    border-left: 2px solid var(--seg);
    transform: none;
  }

  .full {
    border-left-style: dashed;
  }
</style>
