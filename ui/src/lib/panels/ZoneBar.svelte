<!-- A zone's global controls and status (parity checklist §1). -->
<script lang="ts">
  import type { Zone } from "../api/types";
  import type { StartDrag } from "../canvas/pointer";
  import Choice from "../components/Choice.svelte";
  import Pill from "../components/Pill.svelte";
  import type { Reactive } from "../logic/ambient";
  import { audioPill, fpsLabel, outputPill } from "../logic/pills";
  import type { Session } from "../stores/session";
  import { watchSource } from "../stores/topics";
  import Brightness from "./Brightness.svelte";

  interface Props {
    session: Session;
    zone: Zone;
    /** Brightness, 0-1 of full output. */
    master: number;
    /** The source the zone's strip plays. */
    sourceId: string;
    startDrag: StartDrag;
    onbrightness: (master: number) => void;
    onreactive: (mode: Reactive) => void;
    onoutput: () => void;
    onambient: () => void;
    onmusic: () => void;
  }

  let { session, zone, master, sourceId, startDrag, onbrightness, onreactive, onoutput, onambient, onmusic }: Props =
    $props();

  // svelte-ignore state_referenced_locally
  const live = session.live;

  const MODES = [
    ["on", "On", "The segments follow the music"],
    ["auto", "Auto", "Follows the music, and fades to the ambient light once it has been quiet for a while"],
    ["off", "Off", "Shows the ambient light and ignores the audio"],
  ] as const;

  $effect(() => watchSource(session, sourceId, ["input", "beat", "media"]));
  const source = $derived($live.status?.sources[sourceId]);
  const input = $derived(source?.input);
  const beat = $derived(source?.beat);
  const media = $derived(source?.media);
  const ambient = $derived($live.status?.zones[zone.id]?.ambient ?? 0);
  const online = $derived(!!$live.status);
  const audio = $derived(audioPill(online, input));
  const output = $derived(outputPill(zone, $live.status));
</script>

<div class="bar">
  <div class="pills">
    <Pill label={audio.label} status={audio.status} />
    <Pill label={output.label} status={output.status} />
    <span class="fps" title="Frames rendered a second: one for each packet of audio">{fpsLabel(online, input)}</span>
    {#if media && (media.state === "playing" || media.state === "paused")}
      <button type="button" class={["btn", "playing", { paused: media.state === "paused" }]} onclick={onmusic}>
        {#if media.art}
          <img src={`/api/v1/sources/${sourceId}/media/art?art=${media.art}`} alt="" width="22" height="22" />
        {:else}
          <i aria-hidden="true">♪</i>
        {/if}
        <span>{[media.title, media.artist].filter(Boolean).join(" · ") || "Unknown title"}</span>
      </button>
    {/if}
    {#if beat && beat.bpm > 0}
      <span class="tempo">
        <!-- A new element on each beat, so that its one fade starts again -->
        {#key beat.bar_beat}
          <i class={{ dot: true, first: beat.bar_beat === 0 }} aria-hidden="true"></i>
        {/key}
        {Math.round(beat.bpm)} BPM
      </span>
    {/if}
  </div>
  <div class="controls">
    <Choice label="Audio reactive" options={MODES} value={zone.reactive} onchange={onreactive} />
    <button
      type="button"
      class="btn ambient"
      style:--amb={zone.ambient.color}
      aria-label="Ambient light settings"
      title={`Ambient light: ${zone.ambient.color}, ${zone.ambient.style}`}
      onclick={onambient}
    >
      <i class={{ lit: ambient > 0.01 }}></i>Ambient
    </button>
    <button type="button" class="btn" aria-pressed={zone.active} onclick={onoutput}>Output</button>
  </div>
  <Brightness {master} {startDrag} onchange={onbrightness} />
</div>

<style>
  .bar {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
    background: var(--glass);
    border: 1px solid var(--glass-line);
    border-radius: var(--radius);
    box-shadow: var(--glass-shadow);
    -webkit-backdrop-filter: var(--glass-blur);
    backdrop-filter: var(--glass-blur);
  }

  .pills,
  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .controls {
    gap: 14px;
  }

  .fps {
    color: var(--muted);
    font: 12px var(--mono);
    font-variant-numeric: tabular-nums;
  }

  .playing {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: min(280px, 100%);
  }

  .playing span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .playing i {
    font-style: normal;
  }

  .playing img {
    flex: none;
    border-radius: 50%;
    object-fit: cover;
  }

  .paused {
    opacity: 0.55;
  }

  .tempo {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
    font: 12px var(--mono);
  }

  .dot {
    width: 9px;
    height: 9px;
    background: var(--accent);
    border-radius: 50%;
    opacity: 0.2;
    animation: flash 0.3s ease-out;
  }

  .first {
    background: var(--accent-2);
  }

  @keyframes flash {
    from {
      opacity: 1;
    }
  }

  .ambient {
    display: inline-flex;
    align-items: center;
    gap: 7px;
  }

  .ambient i {
    width: 10px;
    height: 10px;
    background: var(--amb);
    border-radius: 50%;
    opacity: 0.35;
  }

  .ambient i.lit {
    box-shadow: 0 0 10px var(--amb);
    opacity: 1;
  }

  button[aria-pressed="true"] {
    border-color: var(--ok);
  }
</style>
