<!-- The reactive presets (parity checklist §9). Previews move only under the pointer or focus. -->
<script lang="ts">
  import { accentOf, fmtHz, rgba } from "../canvas/paint";
  import Choice from "../components/Choice.svelte";
  import Switch from "../components/Switch.svelte";
  import { matchesReactivePreset } from "../logic/preset-match";
  import { grouped, type Reaction } from "../logic/reactions";
  import type { Segment } from "../logic/segment";

  export type Scope = "selected" | "all" | "new";

  interface Props {
    segment: Segment | undefined;
    reactions: readonly Reaction[];
    onapply: (reaction: Reaction, scope: Scope, keepRange: boolean) => void;
  }

  let { segment, reactions, onapply }: Props = $props();

  const SCOPES = [
    ["selected", "Selected segment"],
    ["all", "All segments"],
    ["new", "As new segment"],
  ] as const;

  let scope = $state<Scope>("selected");
  let keep = $state(false);
  const groups = $derived(grouped(reactions));

  const note = $derived.by(() => {
    if (scope === "all")
      return "Applies the motion to every segment. Each keeps its own frequency range and threshold.";
    if (scope === "new") return "Adds a new segment with the preset on the longest free stretch of LEDs.";
    if (!segment) return "No segment selected: a preset adds a new segment.";
    return keep
      ? `Applies the motion to ${segment.name}, keeping its frequency range and threshold.`
      : `Applies to ${segment.name}.`;
  });

  const active = (reaction: Reaction): boolean =>
    scope === "selected" && !!segment && matchesReactivePreset(segment, reaction, keep);
</script>

<p class="note">How a segment reacts: frequency range, threshold and motion. Colors are not changed.</p>
<div style:--seg={segment ? rgba(accentOf(segment.palette), 1) : "var(--accent)"} class="body">
  <Choice label="Apply presets to" options={SCOPES} value={scope} onchange={(v) => (scope = v)} />
  {#if scope === "selected"}
    <Switch label="Keep frequency range" bind:checked={keep} />
  {/if}
  <p class="note">{note}</p>
  {#each groups as [group, presets] (group)}
    <section>
      <h3 class="section-label">{group}</h3>
      <div class="grid">
        <!-- Two packs may name a preset alike -->
        {#each presets as preset (preset)}
          <button type="button" class="tile" aria-pressed={active(preset)} onclick={() => onapply(preset, scope, keep)}>
            <span class="preview {preset.anim}" style:--dur={`${preset.seconds}s`} aria-hidden="true">
              {#each [0, 1, 2, 3, 4] as i (i)}<i style:--i={i}></i>{/each}
            </span>
            <span class="text">
              <strong>{preset.name}</strong>
              <small>{fmtHz(preset.range.freq_lo)}–{fmtHz(preset.range.freq_hi)} · {preset.description}</small>
            </span>
            <span class="tempo">{preset.tempo}</span>
          </button>
        {/each}
      </div>
    </section>
  {/each}
</div>

<style>
  .body,
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(250px, 100%), 1fr));
    gap: 8px;
  }

  .tile {
    display: grid;
    grid-template-columns: 34px minmax(0, 1fr) auto;
    gap: 10px;
    align-items: center;
    min-height: 56px;
    padding: 8px 10px;
    background: var(--panel-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-row);
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .tile:is(:hover, :active) {
    border-color: var(--line-2);
    background: var(--hover);
  }

  .tile[aria-pressed="true"] {
    border-color: var(--seg);
    box-shadow: inset 0 0 0 1px var(--seg);
  }

  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  strong {
    font-size: 13px;
  }

  small,
  .tempo {
    color: var(--muted);
    font-size: 11.5px;
  }

  .tempo {
    align-self: start;
  }

  .preview {
    display: flex;
    gap: 2px;
    height: 24px;
  }

  .preview i {
    flex: 1;
    background: var(--seg);
    border-radius: 2px;
    opacity: 0.85;
    transform-origin: bottom;
  }

  /* Nothing moves at rest: an animation starts under the pointer or focus, or while pressed */
  .tile:is(:hover, :focus-visible, :active) .preview i {
    animation: breathe var(--dur) infinite ease-in-out;
  }

  .tile:is(:hover, :focus-visible, :active) .kick i {
    animation: kick var(--dur) infinite ease-out;
  }

  .tile:is(:hover, :focus-visible, :active) .heartbeat i {
    animation: heart var(--dur) infinite ease-out;
  }

  .tile:is(:hover, :focus-visible, :active) .meter i {
    animation: meter var(--dur) infinite ease-out;
    animation-delay: calc(var(--i) * var(--dur) * 0.07);
  }

  .tile:is(:hover, :focus-visible, :active) .eq i {
    animation: eq calc(var(--dur) * (0.7 + var(--i) * 0.17)) infinite ease-in-out alternate;
    animation-delay: calc(var(--i) * -0.13s);
  }

  .tile:is(:hover, :focus-visible, :active) .drift i {
    animation:
      drift var(--dur) infinite linear,
      breathe calc(var(--dur) / 2) infinite ease-in-out;
  }

  .tile:is(:hover, :focus-visible, :active) .twinkle i {
    animation: twinkle var(--dur) infinite;
    animation-delay: calc(var(--i) * var(--dur) * -0.37);
  }

  /* A finger leaves :hover behind on what it tapped last */
  @media (hover: none) {
    .tile:hover:not(:active, :focus-visible) .preview i {
      animation: none;
    }
  }

  @keyframes kick {
    from {
      opacity: 1;
    }
    to {
      opacity: 0.08;
    }
  }

  @keyframes heart {
    0% {
      opacity: 1;
    }
    10% {
      opacity: 0.5;
    }
    16% {
      opacity: 0.95;
    }
    100% {
      opacity: 0.08;
    }
  }

  @keyframes breathe {
    0%,
    100% {
      opacity: 0.12;
    }
    50% {
      opacity: 1;
    }
  }

  @keyframes meter {
    0%,
    100% {
      opacity: 0.1;
    }
    8%,
    55% {
      opacity: 1;
    }
  }

  @keyframes eq {
    from {
      transform: scaleY(0.2);
    }
    to {
      transform: scaleY(1);
    }
  }

  @keyframes drift {
    from {
      filter: hue-rotate(0deg);
    }
    to {
      filter: hue-rotate(360deg);
    }
  }

  @keyframes twinkle {
    0% {
      opacity: 1;
    }
    50% {
      opacity: 0.35;
    }
    100% {
      opacity: 0.9;
    }
  }
</style>
