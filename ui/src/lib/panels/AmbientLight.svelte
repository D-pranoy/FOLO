<!-- What the lights show without the audio (parity checklist §10). -->
<script lang="ts">
  import type { Zone } from "../api/types";
  import type { StartDrag } from "../canvas/pointer";
  import Choice from "../components/Choice.svelte";
  import RangeField from "../components/RangeField.svelte";
  import Stepper from "../components/Stepper.svelte";
  import { coarse } from "../layout";
  import { formatSeconds, IDLE_STEPS, idleStep, showing, type Reactive } from "../logic/ambient";
  import { percentFromScale, scaleFromPercent } from "../logic/brightness";
  import type { Session } from "../stores/session";
  import { watchSource } from "../stores/topics";

  interface Props {
    session: Session;
    zone: Zone;
    startDrag: StartDrag;
    sourceId: string;
    onreactive: (mode: Reactive) => void;
    onchange: (ambient: Zone["ambient"]) => void;
  }

  let { session, zone, sourceId, startDrag, onreactive, onchange }: Props = $props();

  // svelte-ignore state_referenced_locally
  const live = session.live;

  const COLOURS = [
    ["#0033CC", "Deep blue"],
    ["#000080", "Navy"],
    ["#4B00FF", "UV"],
    ["#FF3399", "Pink"],
    ["#FF00FF", "Magenta"],
    ["#800080", "Purple"],
    ["#8F00FF", "Violet"],
    ["#4B0082", "Indigo"],
  ] as const;
  const MODES = [
    ["on", "On"],
    ["auto", "Auto"],
    ["off", "Off"],
  ] as const;
  const STYLES = [
    ["solid", "Solid", "A steady color"],
    ["breathe", "Breathe", "Slowly brightens and dims"],
  ] as const;

  $effect(() => watchSource(session, sourceId, ["media"]));
  const ambient = $derived(zone.ambient);
  const media = $derived($live.status?.sources[sourceId]?.media);
  const paused = $derived(ambient.on_pause && (media?.state === "paused" || media?.state === "stopped"));
  const now = $derived(showing($live.status?.zones[zone.id], zone.reactive, ambient.idle_after, paused));

  const set = (change: Partial<Zone["ambient"]>): void => onchange({ ...ambient, ...change });
  const later = (by: 1 | -1): void => set({ idle_after: IDLE_STEPS[idleStep(ambient.idle_after) + by] ?? 5 });
</script>

<div class="body" style:--seg={ambient.color}>
  <p class="note">
    What the lights show when audio reactive is off, or in Auto once the music has been quiet for a while. It fades in
    and out.
  </p>
  <Choice label="Reactive mode" options={MODES} value={zone.reactive} onchange={onreactive} />
  <div class="swatches" role="group" aria-label="Ambient color">
    {#each COLOURS as [color, name] (color)}
      <button
        type="button"
        class="swatch"
        style:background={color}
        aria-label={name}
        aria-pressed={ambient.color.toUpperCase() === color}
        onclick={() => set({ color })}
      ></button>
    {/each}
    <input
      type="color"
      aria-label="Custom ambient color"
      value={ambient.color.toLowerCase()}
      oninput={(event) => set({ color: event.currentTarget.value.toUpperCase() })}
    />
  </div>
  <Choice label="Ambient style" options={STYLES} value={ambient.style} onchange={(style) => set({ style })} />
  <RangeField
    label="Brightness"
    unit="%"
    min={0}
    max={100}
    step={1}
    value={percentFromScale(ambient.level)}
    {startDrag}
    onchange={(v) => set({ level: scaleFromPercent(v) })}
  />
  {#if zone.reactive === "auto"}
    <div class="idle">
      <span class="note">Switch after</span>
      {#if coarse.current}
        <Stepper
          label="Switch sooner"
          direction={-1}
          disabled={idleStep(ambient.idle_after) === 0}
          onstep={() => later(-1)}
        />
      {/if}
      <input
        type="range"
        aria-label="Switch to ambient light after"
        aria-valuetext={formatSeconds(ambient.idle_after)}
        min="0"
        max={IDLE_STEPS.length - 1}
        step="1"
        value={idleStep(ambient.idle_after)}
        oninput={(event) => set({ idle_after: IDLE_STEPS[event.currentTarget.valueAsNumber] ?? 5 })}
      />
      {#if coarse.current}
        <Stepper
          label="Switch later"
          direction={1}
          disabled={idleStep(ambient.idle_after) === IDLE_STEPS.length - 1}
          onstep={() => later(1)}
        />
      {/if}
      <span class="note">{formatSeconds(ambient.idle_after)}</span>
    </div>
  {/if}
  <p class="now {now.state}">{now.text}</p>
</div>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .swatches {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .swatch,
  input[type="color"] {
    width: 36px;
    height: 36px;
    padding: 0;
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    cursor: pointer;
  }

  .swatch[aria-pressed="true"] {
    outline: 2px solid var(--text);
    outline-offset: 1px;
  }

  input[type="color"] {
    background: none;
  }

  @media (pointer: coarse) {
    .swatch,
    input[type="color"] {
      width: 48px;
      height: 48px;
    }
  }

  .idle {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .idle input {
    flex: 1;
    min-height: 32px;
    accent-color: var(--seg);
  }

  .idle .note {
    white-space: nowrap;
  }

  @media (pointer: coarse) {
    .idle {
      flex-wrap: wrap;
    }

    .idle .note:first-child {
      flex: 1 0 100%;
    }
  }

  .now {
    font-size: 12.5px;
  }

  .ambient {
    color: var(--text);
  }
</style>
