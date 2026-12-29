<!-- A labelled slider with a number beside it. -->
<script lang="ts">
  import { tick } from "svelte";

  import { createHold, noDrag, type StartDrag } from "../canvas/pointer";
  import { coarse } from "../layout";
  import { isCurved, nudged, position, STEPS, valueAt, within, type Scale } from "../logic/slider";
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

  const slider = $derived<Scale>({ min, max, step, scale, log, power });
  const curved = $derived(isCurved(slider));

  /** A position of a curved slider may be too little to change the value, so an arrow key goes by the value. */
  async function arrow(event: KeyboardEvent): Promise<void> {
    if (!curved || event.ctrlKey || event.altKey || event.metaKey) return;
    const by =
      event.key === "ArrowRight" || event.key === "ArrowUp"
        ? 1
        : event.key === "ArrowLeft" || event.key === "ArrowDown"
          ? -1
          : 0;
    if (!by) return;
    event.preventDefault();
    onchange(nudged(slider, value, by));
    // The slider has the focus, so `follow` leaves it alone
    await tick();
    range.value = String(position(slider, value));
  }

  const curve = {
    place: (v: number): number => position(slider, v) / STEPS,
    at: (place: number): number => valueAt(slider, place * STEPS),
  };
  const next = (direction: 1 | -1): number =>
    stepped(value, direction, curved ? { min, max, step, curve } : { min, max, step });

  let range: HTMLInputElement;
  let number: HTMLInputElement;
  const shown = $derived(Number((value * scale).toFixed(digits)));
  const share = $derived(curved ? position(slider, value) / STEPS : (within(slider, value) - min) / (max - min));

  // The one that has focus is being used: a change from elsewhere reaches it when it is left
  function sync(input: HTMLInputElement, to: number): void {
    if (document.activeElement !== input) input.value = String(to);
  }
  function follow(): void {
    // The browser fits a slider's value to these
    void [min, max, step];
    sync(range, position(slider, value));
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
    if (Number.isFinite(v)) onchange(within(slider, v / scale));
    // Shows what was taken, which may not be what was typed
    await tick();
    input.value = String(shown);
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
      bind:this={range}
      type="range"
      class={{ gradient }}
      style:--pct={gradient ? `${(share * 100).toFixed(1)}%` : undefined}
      aria-label={label}
      min={curved ? 0 : min * scale}
      max={curved ? STEPS : max * scale}
      step={curved ? 1 : step * scale}
      aria-valuetext={`${shown} ${unit}`.trim()}
      onkeydown={(event) => void arrow(event)}
      onpointerdown={begin}
      oninput={(event) => onchange(valueAt(slider, event.currentTarget.valueAsNumber))}
      onblur={follow}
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
