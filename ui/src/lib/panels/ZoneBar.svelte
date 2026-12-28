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
  import { stripZones } from "../logic/strip-zones";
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
  // svelte-ignore state_referenced_locally
  const zones = session.zones;
  /** With more zones than one, the switch says whose lights it means. */
  const whose = $derived.by(() => {
    const all = stripZones($zones.doc?.zones ?? []);
    const name = all.find((each) => each.id === zone.id)?.name;
    return all.length > 1 && name ? ` in ${name}` : "";
  });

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
    if (!zone.active) return { label: "Lights off", status: "off" as const };
    const bad = providers.find((p) => p.state === "error" || p.state === "disconnected");
    if (bad) return { label: bad.message ?? "A provider is disconnected", status: "err" as const };
    if (!zone.targets.length) return { label: "No lights in this zone", status: "warn" as const };
    return { label: "Lights on", status: "ok" as const };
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
  <!-- The state is the zone's own: it moves once the controller has done it -->
  <button type="button" role="switch" class="btn lights" aria-checked={zone.active} onclick={onoutput}>
    <span class="track" aria-hidden="true"></span>
    <span class="whose">Lights{whose}</span>
  </button>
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
    <span class="mode" aria-hidden="true">Audio reactive</span>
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
    gap: 8px 14px;
  }

  .mode {
    color: var(--muted);
    font-size: 12.5px;
  }

  /* Off is the lights' own switch above; this row only says what they follow */
  @media (max-width: 599.98px) {
    .mode {
      flex: 1 0 100%;
    }
  }

  .lights {
    display: flex;
    align-items: center;
    align-self: flex-start;
    gap: 10px;
    min-height: 48px;
    font-size: 15px;
    font-weight: 650;
  }

  .whose {
    min-width: 0;
    overflow-wrap: anywhere;
    text-align: left;
  }

  .track {
    position: relative;
    flex: none;
    width: 42px;
    height: 24px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: 999px;
    transition: background 150ms;
  }

  .track::after {
    content: "";
    position: absolute;
    top: 3px;
    left: 3px;
    width: 16px;
    height: 16px;
    background: #fff;
    border-radius: 50%;
    transition: transform 150ms;
  }

  .lights[aria-checked="true"] .track {
    background: var(--ok);
    border-color: transparent;
  }

  .lights[aria-checked="true"] .track::after {
    transform: translateX(18px);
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
</style>
