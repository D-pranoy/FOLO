<!-- A labelled slider with a number beside it. -->
<script lang="ts">
  import { createHold, noDrag, type StartDrag } from "../canvas/pointer";
  import { coarse } from "../layout";
  import { stepped } from "../logic/steps";
  import Stepper from "./Stepper.svelte";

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

  const curve = {
    place: (v: number): number => position(v) / STEPS,
    at: (place: number): number => at(place * STEPS),
  };
  const next = (direction: 1 | -1): number =>
    stepped(value, direction, curved ? { min, max, step, curve } : { min, max, step });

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

  function typed(event: Event & { currentTarget: HTMLInputElement }): void {
    const input = event.currentTarget;
    const v = input.valueAsNumber;
    if (Number.isFinite(v)) onchange(within(v / scale));
    // Shows what was taken, which may not be what was typed
    else input.value = String(Number((value * scale).toFixed(digits)));
  }
</script>

<div class="column">
  <div class={["field", { steppers: coarse.current }]}>
    <span class="label" aria-hidden="true">{label}</span>
    {#if coarse.current}
      <Stepper
        label={`Decrease ${label}`}
        direction={-1}
        disabled={value <= min}
        onpointerdown={begin}
        onstep={() => onchange(next(-1))}
      />
    {/if}
    <input
      type="range"
      aria-label={label}
      min={curved ? 0 : min * scale}
      max={curved ? STEPS : max * scale}
      step={curved ? 1 : step * scale}
      value={position(value)}
      onpointerdown={begin}
      oninput={(event) => onchange(within(at(event.currentTarget.valueAsNumber)))}
    />
    {#if coarse.current}
      <Stepper
        label={`Increase ${label}`}
        direction={1}
        disabled={value >= max}
        onpointerdown={begin}
        onstep={() => onchange(next(1))}
      />
    {/if}
    <input
      type="number"
      aria-label={`${label}, ${unit || "value"}`}
      min={min * scale}
      max={max * scale}
      step={step * scale}
      value={Number((value * scale).toFixed(digits))}
      onchange={typed}
    />
    <span class="unit">{unit}</span>
  </div>
</div>

<style>
  /* The field goes by its column's width, not the window's */
  .column {
    width: 100%;
    container-type: inline-size;
  }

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

  input[type="number"] {
    width: 100%;
    padding: 4px 6px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: 12.5px var(--mono);
  }

  /* Two rows: the name and the number, then the slider over the whole column */
  @container (max-width: 420px) {
    .field:not(.steppers) {
      grid-template-areas: "label number unit" "slider slider slider";
      grid-template-columns: minmax(0, 1fr) 76px 34px;
      gap: 0 8px;
    }

    .label {
      grid-area: label;
    }

    input[type="range"] {
      grid-area: slider;
    }

    input[type="number"] {
      grid-area: number;
    }

    .unit {
      grid-area: unit;
    }
  }

  /* The same for fingers, with the slider between its steppers */
  .field.steppers {
    grid-template-areas: "label label number unit" "less slider slider more";
    grid-template-columns: 48px minmax(0, 1fr) 96px 48px;
    gap: 0 8px;
  }

  .steppers .label {
    grid-area: label;
  }

  .steppers input[type="range"] {
    grid-area: slider;
  }

  .steppers input[type="number"] {
    grid-area: number;
  }

  .steppers .unit {
    grid-area: unit;
  }
</style>
