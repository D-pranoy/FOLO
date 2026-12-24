<!-- A zone's global controls and status (parity checklist §1). -->
<script lang="ts">
  import { untrack } from "svelte";

  import { brightnessKey } from "../a11y/shortcuts";
  import type { Zone } from "../api/types";
  import type { StartDrag } from "../canvas/pointer";
  import Choice from "../components/Choice.svelte";
  import Live from "../components/Live.svelte";
  import Pill from "../components/Pill.svelte";
  import RangeField from "../components/RangeField.svelte";
  import type { Reactive } from "../logic/ambient";
  import { percentFromScale, scaleFromPercent } from "../logic/brightness";
  import type { Session } from "../stores/session";
  import { watchSource } from "../stores/topics";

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
  // The providers that drive this zone's lights
  const providers = $derived.by(() => {
    const ids = new Set(zone.targets.map((t) => t.provider.instance));
    return [...ids].flatMap((id) => {
      const status = id ? $live.status?.providers[id] : undefined;
      return status ? [status] : [];
    });
  });
  const output = $derived.by(() => {
    if (!zone.active) return { label: "Output off", status: "off" as const };
    const bad = providers.find((p) => p.state === "error" || p.state === "disconnected");
    if (bad) return { label: bad.message ?? "A provider is disconnected", status: "err" as const };
    if (!zone.targets.length) return { label: "No lights in this zone", status: "warn" as const };
    return { label: "Output on", status: "ok" as const };
  });
  const audio = $derived.by(() => {
    if (!$live.status) return { label: "Offline", status: "err" as const };
    if (!input) return { label: "No audio", status: "warn" as const };
    if (input.state === "ok") return { label: input.label, status: "ok" as const };
    return { label: input.message ?? "No audio", status: "warn" as const };
  });

  // The input as it is said: from the first one on, also when it goes away. A
  // lost connection says nothing about it, and is said elsewhere
  let heard = $state<string>();
  $effect.pre(() => {
    const now = $live.status && (input || untrack(() => heard) !== undefined) ? audio.label : undefined;
    if (now !== undefined) heard = now;
  });

  const percent = $derived(percentFromScale(master));

  function keys(event: KeyboardEvent): void {
    const by = brightnessKey(event);
    if (!by) return;
    event.preventDefault();
    onbrightness(scaleFromPercent(percent + 5 * by));
  }
</script>

<svelte:window onkeydown={keys} />

<div class="bar">
  <div class="pills">
    <Pill label={audio.label} status={audio.status} />
    <Pill label={output.label} status={output.status} />
    <!-- From their first news on, so that opening the page says nothing; PageStatus says "Offline" -->
    {#if heard !== undefined}<Live text={heard} delay={1500} />{/if}
    {#if $live.status}<Live text={output.label} delay={1500} />{/if}
    {#if media && (media.state === "playing" || media.state === "paused")}
      <button type="button" class={["btn", "playing", { paused: media.state === "paused" }]} onclick={onmusic}>
        <span class="sign" aria-hidden="true">{media.state === "paused" ? "⏸" : "♪"}</span>
        <span>
          {media.state === "paused" ? "Paused: " : ""}{[media.title, media.artist].filter(Boolean).join(" · ") ||
            "Unknown title"}
        </span>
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
  <RangeField
    label="Brightness"
    unit="%"
    min={0}
    max={100}
    step={1}
    value={percent}
    {startDrag}
    onchange={(v) => onbrightness(scaleFromPercent(v))}
  />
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

  .playing {
    display: inline-flex;
    gap: 6px;
    max-width: min(280px, 100%);
  }

  .playing span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .playing .sign {
    flex: none;
  }

  .paused {
    border-style: dashed;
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
