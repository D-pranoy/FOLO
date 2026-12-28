<!-- The segments as rows; the meters move by transform, outside component state. -->
<script lang="ts">
  import { SvelteMap } from "svelte/reactivity";

  import { accentOf, fmtHz, rgba } from "../canvas/paint";
  import { recentAverage } from "../canvas/analyzer";
  import type { Feed } from "../canvas/feed";
  import Switch from "../components/Switch.svelte";
  import { longPress } from "../gestures/longpress";
  import type { Segment } from "../logic/segment";
  import { setBar } from "../render/bars";

  interface Props {
    segments: readonly Segment[];
    selected: string | null;
    feed: Feed;
    /** Selecting one opens it in a sheet. */
    opens?: boolean;
    onselect: (id: string) => void;
    /** A long press or a right click on a row. */
    onmenu: (segment: Segment) => void;
    onchange: (segment: Segment) => void;
  }

  let { segments, selected, feed, opens = false, onselect, onmenu, onchange }: Props = $props();

  const MODES: Record<Segment["mode"], string> = {
    fill: "Fill",
    pulse: "Pulse",
    spectrum: "Spectrum",
    shift: "Color shift",
    scroll: "Scroll",
    drops: "Drops",
    scan: "Scan",
    wipe: "Wipe",
    flow: "Flow",
    fire: "Fire",
  };
  const BEATS: Record<string, string> = { "0.5": "½ beat", "1": "Beat", "2": "2 beats", "4": "Bar" };

  function meta(s: Segment): string {
    const trigger =
      s.trigger === "hits" ? " · Hits" : s.trigger === "beat" ? ` · ${BEATS[String(s.beats)] ?? "Beat"}` : "";
    return `LED ${s.start}–${s.end} · ${fmtHz(s.freq_lo)}–${fmtHz(s.freq_hi)} · ${MODES[s.mode]}${trigger}`;
  }

  const gradient = (palette: readonly string[]): string =>
    palette.length > 1 ? `linear-gradient(135deg, ${palette.join(",")})` : (palette[0] ?? "transparent");

  /** How far the band's level is between the threshold and the ceiling. */
  function share(s: Segment): number {
    const level = feed.levels()[s.id];
    if (!level) return 0;
    const base = s.trigger === "hits" ? recentAverage(feed.levels(), s.id) : 0;
    return ((level[0] ?? -120) - base - s.threshold) / (s.ceiling - s.threshold);
  }

  let list: HTMLElement;
  /** Focuses a segment's row, after a change took what had focus away. */
  export const row = (id: string | null): HTMLElement | null =>
    list.querySelector<HTMLElement>(`[data-segment="${CSS.escape(id ?? "")}"]`);

  const uid = $props.id();
  const meters = new SvelteMap<string, HTMLElement>();
  function update(): void {
    for (const s of segments) {
      const bar = meters.get(s.id);
      if (bar) setBar(bar, share(s));
    }
  }
  $effect(() => feed.watch(update));
  $effect(() => {
    void segments;
    update();
  });

  function meter(id: string) {
    return (bar: HTMLElement) => {
      meters.set(id, bar);
      return () => meters.delete(id);
    };
  }
</script>

{#if !segments.length}
  <p class="empty">No segments yet. Use Add segment or Auto split, or draw one on the LED track or the spectrum.</p>
{/if}
<ul bind:this={list}>
  {#each segments as segment (segment.id)}
    <li
      class={{ selected: segment.id === selected, muted: !segment.enabled }}
      style:--seg={rgba(accentOf(segment.palette), 1)}
      data-long-press
      {@attach longPress(() => onmenu(segment))}
    >
      <button
        type="button"
        class="pick"
        aria-pressed={segment.id === selected}
        aria-haspopup={opens ? "dialog" : undefined}
        aria-label={`Select ${segment.name}`}
        aria-describedby={`${uid}-${segment.id}`}
        data-segment={segment.id}
        onclick={(event) => {
          // Safari's clicks focus no button, and Delete goes by the focus
          event.currentTarget.focus();
          onselect(segment.id);
        }}
      >
        <span class="swatch" style:background={gradient(segment.palette)}></span>
        <span class="meta">
          <strong>{segment.name}</strong>
          <small id={`${uid}-${segment.id}`}>{meta(segment)}</small>
        </span>
        <span class="meter" aria-hidden="true"><i {@attach meter(segment.id)}></i></span>
      </button>
      <button
        type="button"
        class="btn solo"
        aria-pressed={segment.solo}
        aria-label={`Solo ${segment.name}`}
        title="Solo: only soloed segments light up"
        onclick={() => onchange({ ...segment, solo: !segment.solo })}
      >
        S
      </button>
      <span class="on">
        <Switch
          label={`${segment.name} on`}
          hideLabel
          checked={segment.enabled}
          onchange={(enabled) => onchange({ ...segment, enabled })}
        />
      </span>
    </li>
  {/each}
</ul>

<style>
  /* A row is as narrow in a tablet's pane as on a phone */
  ul {
    container-type: inline-size;
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .empty {
    color: var(--muted);
  }

  li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 4px 10px 4px 4px;
    background: var(--panel-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-row);
  }

  .selected {
    box-shadow: inset 0 0 0 1px var(--seg);
  }

  .pick {
    flex: 1;
    display: grid;
    grid-template-columns: 30px minmax(0, 1fr) minmax(40px, 90px);
    align-items: center;
    gap: 12px;
    min-height: 48px;
    min-width: 0;
    padding: 2px 6px;
    background: none;
    border: 0;
    border-radius: var(--radius-control);
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .swatch {
    width: 30px;
    height: 30px;
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
  }

  /* The swatch alone: dimmed text would be too faint to read */
  .muted .swatch {
    opacity: 0.45;
  }

  .meta {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  strong,
  small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  small {
    color: var(--muted);
    font-size: 12px;
  }

  .meter {
    height: 6px;
    overflow: hidden;
    background: var(--well);
    border-radius: 3px;
  }

  .meter i {
    display: block;
    width: 100%;
    height: 100%;
    background: var(--seg);
    transform: scaleX(0);
    transform-origin: left;
  }

  @container (max-width: 480px) {
    .pick {
      grid-template-columns: 26px minmax(0, 1fr) 28px;
      gap: 8px;
      padding: 2px;
    }

    .swatch {
      width: 26px;
      height: 26px;
    }

    small {
      white-space: normal;
    }
  }

  .solo {
    padding: 4px 10px;
  }

  .solo[aria-pressed="true"] {
    background: var(--warn);
    border-color: transparent;
    color: #1a1000;
  }
</style>
