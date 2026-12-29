<!-- Now playing and the beat (parity checklist §11). -->
<script lang="ts">
  import type { Zone } from "../api/types";
  import type { StartDrag } from "../canvas/pointer";
  import RangeField from "../components/RangeField.svelte";
  import Switch from "../components/Switch.svelte";
  import type { Session } from "../stores/session";
  import { writeSource, type Source } from "../stores/source";
  import { toast } from "../stores/toasts";
  import { watchSource } from "../stores/topics";

  interface Props {
    session: Session;
    zone: Zone;
    source: Source;
    startDrag: StartDrag;
    onzone: (change: (zone: Zone) => void) => void;
  }

  let { session, zone, source, startDrag, onzone }: Props = $props();

  // svelte-ignore state_referenced_locally
  const live = session.live;

  const STATES = {
    off: "Media reading is off.",
    unavailable: "Media sessions can't be read here (for example as a Windows service).",
    error: "Couldn't read the media sessions.",
    none: "Nothing is playing.",
    playing: "Playing",
    paused: "Paused",
    stopped: "Stopped",
  } as const;

  // The id alone, so that an edit of the source doesn't subscribe again
  const id = $derived(source.id);
  $effect(() => watchSource(session, id, ["beat", "media"]));
  const status = $derived($live.status?.sources[source.id]);
  const media = $derived(status?.media);
  const beat = $derived(status?.beat);
  const hasTrack = $derived(!!media && ["playing", "paused", "stopped"].includes(media.state));

  async function control(action: "previous" | "play_pause" | "next"): Promise<void> {
    try {
      await session.client.post("/sources/{id}/media/control", { path: { id: source.id }, body: { action } });
    } catch (cause) {
      toast(`Couldn't control the player: ${(cause as Error).message}`);
    }
  }
</script>

<div class="body">
  {#if hasTrack && media}
    <div class="now">
      {#if media.art}
        <img src={`/api/v1/sources/${source.id}/media/art?art=${media.art}`} alt="" width="56" height="56" />
      {:else}
        <span class="art" aria-hidden="true">♪</span>
      {/if}
      <span class="text">
        <strong>{media.title || "Unknown title"}</strong>
        <small>{[media.artist, media.app].filter(Boolean).join(" · ")}</small>
        <small>{STATES[media.state]}</small>
      </span>
    </div>
    <div class="transport">
      <button type="button" class="btn" aria-label="Previous track" onclick={() => void control("previous")}>⏮</button>
      <button type="button" class="btn" aria-label="Play or pause" onclick={() => void control("play_pause")}>⏯</button>
      <button type="button" class="btn" aria-label="Next track" onclick={() => void control("next")}>⏭</button>
    </div>
  {:else}
    <p class="note">{media ? STATES[media.state] : "No live status for the player"}</p>
  {/if}

  <Switch label="Album colors" checked={zone.album_colors} onchange={(v) => onzone((z) => (z.album_colors = v))} />
  {#if zone.album_colors && media?.colors.length}
    <div class="swatches" role="img" aria-label="Colors of the album art">
      {#each media.colors as color, i (i)}<i style:background={color}></i>{/each}
    </div>
  {/if}
  <Switch
    label="Ambient light on pause (in Auto)"
    checked={zone.ambient.on_pause}
    onchange={(v) => onzone((z) => (z.ambient.on_pause = v))}
  />
  <Switch
    label="Read media players"
    checked={source.inputs.media.enabled}
    onchange={(v) => writeSource(session, source, (s) => (s.inputs.media.enabled = v))}
  />

  <div class="beat">
    <span class="dots" role="img" aria-label="Beat of the bar">
      {#each [0, 1, 2, 3] as i (i)}<i class={{ on: !!beat?.locked && beat.bar_beat === i, first: i === 0 }}></i>{/each}
    </span>
    <span class="note">{beat && beat.bpm > 0 ? `${Math.round(beat.bpm)} BPM` : "No tempo yet"}</span>
  </div>
  <RangeField
    label="Beat timing"
    unit="ms"
    min={-200}
    max={200}
    step={5}
    value={zone.beat_offset_ms}
    {startDrag}
    onchange={(v) => onzone((z) => (z.beat_offset_ms = Math.round(v)))}
  />
  <button
    type="button"
    class="btn reset"
    disabled={zone.beat_offset_ms === 0}
    onclick={() => onzone((z) => (z.beat_offset_ms = 0))}
  >
    Reset beat timing
  </button>
</div>

<style>
  .body {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .now,
  .transport,
  .beat,
  .dots,
  .swatches {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  img,
  .art {
    width: 56px;
    height: 56px;
    border-radius: var(--radius-row);
    object-fit: cover;
  }

  .art {
    display: grid;
    place-items: center;
    background: var(--well);
    font-size: 22px;
  }

  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .text strong,
  .text small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  small,
  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .swatches i {
    width: 24px;
    height: 24px;
    border-radius: 6px;
  }

  .dots i {
    width: 10px;
    height: 10px;
    background: var(--accent);
    border-radius: 50%;
    opacity: 0.2;
  }

  .dots .first {
    background: var(--accent-2);
  }

  .dots .on {
    opacity: 1;
  }

  .reset {
    align-self: flex-start;
  }
</style>
