<!-- Everything about the selected segment (parity checklist §7). -->
<script lang="ts">
  import { dbBase, DB_MAX, DB_MIN } from "../canvas/analyzer";
  import type { Feed } from "../canvas/feed";
  import { accentOf, fmtHz, rgba, swatchOf } from "../canvas/paint";
  import type { StartDrag } from "../canvas/pointer";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import RangeField from "../components/RangeField.svelte";
  import Switch from "../components/Switch.svelte";
  import { enforce, switchTrigger } from "../logic/limits";
  import { fieldsOf, MORE, withValue, type Field, type Params } from "../logic/fields";
  import { HINTS, SECTIONS } from "../logic/hints";
  import type { ParamsSchema } from "../logic/params";
  import type { Segment } from "../logic/segment";
  import { BANDS } from "../logic/segments";
  import { setBar, setSpan, setText } from "../render/bars";
  import Fields from "./Fields.svelte";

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

  // Every field but the segment's own place comes from the schema
  const fields = $derived(fieldsOf(schema, segment as unknown as Params, HINTS["audio-visualizer"]));
  const under = (section: string): Field[] => fields.filter((f) => f.section === section);
  /** What the effect gained since this UI named its parameters. */
  const others = $derived(fields.filter((f) => !Object.values<string>(SECTIONS).includes(f.section)));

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

  function setField(path: readonly string[], value: unknown): void {
    if (path[0] === "trigger") {
      const next = { ...segment };
      switchTrigger(next, value as Segment["trigger"], feed.levels()[segment.id]?.[2] ?? -60, ledCount);
      onchange(next);
      return;
    }
    const next = withValue(segment as unknown as Params, path, value) as unknown as Segment;
    enforce(next, path[0] as keyof Segment, ledCount);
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
    <span class="swatch" aria-hidden="true" style:background={swatchOf(segment.palette)}></span>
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
    <Fields fields={under(SECTIONS.reacts)} {palettes} {startDrag} onchange={setField} />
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
    <Fields fields={under(SECTIONS.response)} {palettes} {startDrag} onchange={setField} />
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
    <Fields fields={under(SECTIONS.leds)} {palettes} {startDrag} onchange={setField} />
  </section>

  <section>
    <h3 class="section-label">Colors</h3>
    <Fields fields={under(SECTIONS.colors)} {palettes} {startDrag} onchange={setField} />
  </section>

  {#if others.length}
    <section>
      <h3 class="section-label">{MORE}</h3>
      <Fields fields={others} {palettes} {startDrag} onchange={setField} titled />
    </section>
  {/if}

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

  .swatch {
    flex: none;
    width: 30px;
    height: 30px;
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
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
