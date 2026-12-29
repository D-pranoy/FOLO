<!-- One source: its link, its name and role, and its inputs; a paired one can be unpaired. -->
<script lang="ts">
  import type { StartDrag } from "../canvas/pointer";
  import Card from "../components/Card.svelte";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import Pill from "../components/Pill.svelte";
  import Switch from "../components/Switch.svelte";
  import AudioInput from "../panels/AudioInput.svelte";
  import type { Session } from "../stores/session";
  import { writeSource, type Source } from "../stores/source";
  import { toast } from "../stores/toasts";
  import { wizardHref } from "../wizards/screen/screen";
  import ScreenInputs from "./ScreenInputs.svelte";
  import { link, LOCAL, sourceName } from "./sources";

  interface Props {
    session: Session;
    source: Source;
    startDrag: StartDrag;
  }

  let { session, source, startDrag }: Props = $props();

  // svelte-ignore state_referenced_locally
  const { app, live } = session;
  const state = $derived(link($live.status?.sources[source.id]?.state));
  const title = $derived(sourceName([source], source.id));

  async function unpair(): Promise<void> {
    const name = source.name;
    try {
      await session.run((client) => client.delete("/sources/{id}", { path: { id: source.id } }));
      toast(`Unpaired ${name}`);
    } catch (cause) {
      toast(`Couldn't unpair ${name}: ${(cause as Error).message}`);
    }
  }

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
  {#if $app.info?.role === "controller"}
    <a class="btn" href={wizardHref(source.id)}>Set up screen sync</a>
  {/if}

  {#if source.id !== LOCAL}
    <p class="note">
      Unpairing ends its link at once. It is refused until it gets a new invite, so cancel any invite it could still
      use.
    </p>
    <div class="unpair">
      <ConfirmButton label="Unpair" confirm="Unpair it?" onconfirm={() => void unpair()} />
    </div>
  {/if}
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

  .unpair {
    align-self: flex-start;
  }

  a.btn {
    display: inline-flex;
    align-items: center;
    align-self: flex-start;
    text-decoration: none;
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
