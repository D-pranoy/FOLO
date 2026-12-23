<!-- One source: its link, its name and role, and its inputs. Unpairing arrives with the node's endpoint. -->
<script lang="ts">
  import type { StartDrag } from "../canvas/pointer";
  import Card from "../components/Card.svelte";
  import Pill from "../components/Pill.svelte";
  import Switch from "../components/Switch.svelte";
  import AudioInput from "../panels/AudioInput.svelte";
  import type { Session } from "../stores/session";
  import { writeSource, type Source } from "../stores/source";
  import ScreenInputs from "./ScreenInputs.svelte";
  import { link, LOCAL, sourceName } from "./sources";

  interface Props {
    session: Session;
    source: Source;
    startDrag: StartDrag;
  }

  let { session, source, startDrag }: Props = $props();

  // svelte-ignore state_referenced_locally
  const live = session.live;
  const state = $derived(link($live.status?.sources[source.id]?.state));
  const title = $derived(sourceName([source], source.id));

  function rename(input: HTMLInputElement): void {
    const name = input.value.trim();
    if (name) writeSource(session, source, (s) => (s.name = name));
    else input.value = source.name;
  }
</script>

<Card {title} key={`source-${source.id}`} folded={source.id !== LOCAL}>
  <div class="head">
    <Pill label={state.label} status={state.status} />
    {#if source.id !== LOCAL}
      <span class="note">
        {source.role === "owner" ? "This controller owns it" : "This controller only receives its surfaces"}
      </span>
    {/if}
  </div>
  {#if source.id !== LOCAL}
    <label class="name">
      <span class="note">Name</span>
      <input type="text" maxlength="64" value={source.name} onchange={(event) => rename(event.currentTarget)} />
    </label>
  {/if}

  <h3 class="section-label">Audio</h3>
  <AudioInput {session} {source} {startDrag} />

  <h3 class="section-label">Now playing</h3>
  <Switch
    label="Follow the media player"
    checked={source.inputs.media.enabled}
    onchange={(enabled) => writeSource(session, source, (s) => (s.inputs.media.enabled = enabled))}
  />

  <h3 class="section-label">Screens</h3>
  <ScreenInputs {session} {source} />
</Card>

<style>
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .name {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  input {
    min-height: 40px;
    padding: 4px 8px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }
</style>
