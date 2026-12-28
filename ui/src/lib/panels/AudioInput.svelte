<!-- What the engine listens to (parity checklist §12). -->
<script lang="ts">
  import type { StartDrag } from "../canvas/pointer";
  import RangeField from "../components/RangeField.svelte";
  import Switch from "../components/Switch.svelte";
  import { sourceGroups, sourceValue, withSource, type InputList } from "../logic/audio-source";
  import { setBar, setText } from "../render/bars";
  import type { Session } from "../stores/session";
  import { writeSource, type Source } from "../stores/source";
  import { watchSource } from "../stores/topics";

  interface Props {
    session: Session;
    source: Source;
    startDrag: StartDrag;
  }

  let { session, source, startDrag }: Props = $props();

  // svelte-ignore state_referenced_locally
  const live = session.live;
  const REFRESH_MS = 5000;

  const audio = $derived(source.inputs.audio);
  // The id alone, so that an edit of the source doesn't subscribe again
  const id = $derived(source.id);
  $effect(() => watchSource(session, id, ["input"]));
  const input = $derived($live.status?.sources[source.id]?.input);
  let list = $state.raw<InputList | null>(null);
  const groups = $derived(sourceGroups(list, audio));

  async function scan(): Promise<void> {
    try {
      list = await session.client.get("/sources/{id}/inputs", { path: { id: source.id } });
    } catch {
      // The last list stays; the status line says what is wrong with the input
    }
  }

  // The card is only mounted while it is open
  $effect(() => {
    void scan();
    const timer = setInterval(() => {
      if (!document.hidden) void scan();
    }, REFRESH_MS);
    return () => clearInterval(timer);
  });

  const line = $derived.by(() => {
    if (!input) return "No live status for the input";
    if (input.state !== "ok") return input.message ?? (input.state === "error" ? "The input failed" : "Starting…");
    const parts = [`${input.rate / 1000} kHz`, `${input.channels} ch`];
    parts.push(`${Math.round(input.packets_per_s)} packets/s`, `${Math.round(input.delay_ms)} ms delay`);
    if (input.glitches) parts.push(`${input.glitches} glitch${input.glitches === 1 ? "" : "es"}`);
    return parts.join(" · ");
  });

  // −60…0 dBFS, outside component state
  const bars: HTMLElement[] = [];
  const values: HTMLElement[] = [];
  $effect(() => {
    for (const i of [0, 1]) {
      const db = input?.peaks_db[i];
      const bar = bars[i];
      const value = values[i];
      if (bar) setBar(bar, db === undefined ? 0 : (db + 60) / 60);
      if (value) setText(value, db === undefined || db <= -60 ? "–" : `${db.toFixed(0)} dB`);
    }
  });

  const signed = (db: number): string => `${db > 0 ? "+" : ""}${db.toFixed(1)} dB`;
  const set = (change: Partial<typeof audio>): void =>
    writeSource(session, source, (s) => Object.assign(s.inputs.audio, change));
</script>

<div class="body">
  <label class="pick">
    <span class="note">Listen to</span>
    <select value={sourceValue(audio)} onchange={(event) => set(withSource(audio, event.currentTarget.value))}>
      {#each groups as group (group.label)}
        <optgroup label={group.label}>
          {#each group.options as [value, text] (value)}
            <option {value}>{text}</option>
          {/each}
        </optgroup>
      {/each}
    </select>
  </label>
  {#if !audio.app && audio.device === "default"}
    <p class="note">The default output is whichever the system plays on, and changes with it.</p>
  {/if}
  <button type="button" class="btn start" onclick={() => void scan()}>Rescan</button>
  <p class="note" role="status">{line}</p>
  {#each ["L", "R"] as name, i (name)}
    <div class="row">
      <span class="note">{name}</span>
      <span class="meter" aria-hidden="true"><i bind:this={bars[i]}></i></span>
      <span class="note mono" bind:this={values[i]}></span>
    </div>
  {/each}
  <span
    class={["clip", { on: input?.clip }]}
    role="img"
    aria-label={input?.clip ? "Clipping" : "Not clipping"}
    title="Lights up when the audio reaches full scale and distorts"
  >
    CLIP
  </span>
  <RangeField
    label="Gain"
    unit="dB"
    min={-24}
    max={24}
    step={0.5}
    digits={1}
    value={audio.gain}
    {startDrag}
    onchange={(gain) => set({ gain })}
  />
  <button type="button" class="btn start" disabled={audio.gain === 0} onclick={() => set({ gain: 0 })}>
    Reset gain
  </button>
  <Switch label="Auto level" checked={audio.auto_level} onchange={(auto_level) => set({ auto_level })} />
  {#if audio.auto_level && input}
    <p class="note">Auto level adds {signed(input.auto_gain_db)} now.</p>
  {/if}
  <p class="note">
    Only one app: the lights follow just that app, so game sounds and notifications leave them alone. Auto level keeps
    quiet and loud songs at a similar strength.
  </p>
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

  .pick {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  select {
    min-height: 40px;
    padding: 4px 8px;
    background: var(--glass-solid);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  .start {
    align-self: flex-start;
  }

  .row {
    display: grid;
    grid-template-columns: 14px minmax(0, 1fr) 56px;
    align-items: center;
    gap: 8px;
  }

  .meter {
    height: 8px;
    overflow: hidden;
    background: var(--well);
    border-radius: 4px;
  }

  .meter i {
    display: block;
    width: 100%;
    height: 100%;
    background: var(--ok);
    transform: scaleX(0);
    transform-origin: left;
  }

  .clip {
    align-self: flex-start;
    color: var(--muted);
    font: 11px var(--mono);
  }

  .clip.on {
    color: var(--err-text);
    font-weight: 700;
  }
</style>
