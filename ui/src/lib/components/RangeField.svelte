<!-- A labelled slider with a number beside it. -->
<script lang="ts">
  import { tick } from "svelte";

  import { createHold, noDrag, type StartDrag } from "../canvas/pointer";

  interface Props {
    label: string;
    value: number;
    min: number;
    max: number;
    step: number;
    unit?: string;
    /** What the number shows is the value times this (100 for a percentage). */
    scale?: number;
    digits?: number;
    /** A logarithmic slider; needs `min` above zero. */
    log?: boolean;
    /** Slider position to this power, for ranges whose small values need room. */
    power?: number;
    /** The track brightens up to the thumb. */
    gradient?: boolean;
    onchange: (value: number) => void;
    startDrag?: StartDrag;
  }

  let {
    label,
    value,
    min,
    max,
    step,
    unit = "",
    scale = 1,
    digits = 0,
    log = false,
    power = 0,
    gradient = false,
    onchange,
    startDrag = noDrag,
  }: Props = $props();

  const STEPS = 1000;
  const within = (v: number): number => Math.min(max, Math.max(min, v));
  const curved = $derived(log || power > 0);

  function position(v: number): number {
    if (log) return (Math.log(v / min) / Math.log(max / min)) * STEPS;
    if (power) return Math.pow(within(v) / (max - min) - min / (max - min), 1 / power) * STEPS;
    return v * scale;
  }

  function at(position: number): number {
    if (log) return Number((min * Math.pow(max / min, position / STEPS)).toPrecision(3));
    if (power) return Math.round((min + (max - min) * Math.pow(position / STEPS, power)) / step) * step;
    return position / scale;
  }

  let range: HTMLInputElement;
  let number: HTMLInputElement;
  const shown = $derived(Number((value * scale).toFixed(digits)));
  const share = $derived(curved ? position(value) / STEPS : (within(value) - min) / (max - min));

  // The one that has focus is being used: a change from elsewhere reaches it when it is left
  function sync(input: HTMLInputElement, to: number): void {
    if (document.activeElement !== input) input.value = String(to);
  }
  function follow(): void {
    // The browser fits a slider's value to these
    void [min, max, step];
    sync(range, position(value));
    sync(number, shown);
  }
  $effect(follow);

  // One pointer's drag, ended by that pointer only
  const hold = createHold();
  function end(event: PointerEvent): void {
    if (!hold.owns(event.pointerId)) return;
    stop();
  }
  function stop(): void {
    window.removeEventListener("pointerup", end);
    window.removeEventListener("pointercancel", end);
    hold.drop();
  }
  function begin(event: PointerEvent): void {
    if (!hold.take(event.pointerId, startDrag)) return;
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
  }
  $effect(() => stop);

  async function typed(input: HTMLInputElement): Promise<void> {
    const v = input.valueAsNumber;
    if (Number.isFinite(v)) onchange(within(v / scale));
    // Shows what was taken, which may not be what was typed
    await tick();
    input.value = String(shown);
  }
</script>

<div class="field">
  <span class="label" aria-hidden="true">{label}</span>
  <input
    bind:this={range}
    type="range"
    class={{ gradient }}
    style:--pct={gradient ? `${(share * 100).toFixed(1)}%` : undefined}
    aria-label={label}
    min={curved ? 0 : min * scale}
    max={curved ? STEPS : max * scale}
    step={curved ? 1 : step * scale}
    onpointerdown={begin}
    oninput={(event) => onchange(within(at(event.currentTarget.valueAsNumber)))}
    onblur={follow}
  />
  <input
    bind:this={number}
    type="number"
    aria-label={`${label}, ${unit || "value"}`}
    min={min * scale}
    max={max * scale}
    step={step * scale}
    onchange={(event) => void typed(event.currentTarget)}
    onblur={follow}
  />
  <span class="unit">{unit}</span>
</div>

<style>
  .field {
    display: grid;
    grid-template-columns: 90px minmax(0, 1fr) 72px 40px;
    align-items: center;
    gap: 8px;
  }

  .label,
  .unit {
    color: var(--muted);
    font-size: 12.5px;
  }

  input[type="range"] {
    width: 100%;
    min-height: 32px;
    accent-color: var(--seg);
  }

  .gradient {
    -webkit-appearance: none;
    appearance: none;
    background: none;
    cursor: pointer;
  }

  /* Each engine's own track, which can't share a rule */
  .gradient::-webkit-slider-runnable-track {
    height: 12px;
    background: linear-gradient(90deg, #2b1752, #ffc2e6 var(--pct), var(--well) var(--pct));
    border-radius: 999px;
  }

  .gradient::-moz-range-track {
    height: 12px;
    background: linear-gradient(90deg, #2b1752, #ffc2e6 var(--pct), var(--well) var(--pct));
    border-radius: 999px;
  }

  .gradient::-webkit-slider-thumb {
    -webkit-appearance: none;
    width: 22px;
    height: 22px;
    margin-top: -5px;
    background: #fff;
    border: 3px solid var(--accent);
    border-radius: 50%;
  }

  .gradient::-moz-range-thumb {
    width: 16px;
    height: 16px;
    background: #fff;
    border: 3px solid var(--accent);
    border-radius: 50%;
  }

  input[type="number"] {
    width: 100%;
    padding: 4px 6px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: 12.5px var(--mono);
  }

  @media (pointer: coarse) {
    input[type="range"],
    input[type="number"] {
      min-height: 48px;
    }
  }

  @media (max-width: 600px) {
    .field {
      grid-template-columns: minmax(0, 1fr) 76px 34px;
    }

    .label {
      grid-column: 1 / -1;
    }
  }
</style>
