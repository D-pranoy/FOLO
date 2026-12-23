<!-- Which of a source's screens drive screen sync, and how each is read. -->
<script lang="ts">
  import Switch from "../components/Switch.svelte";
  import type { Session } from "../stores/session";
  import { writeSource, type Source } from "../stores/source";
  import { screenRows, withScreen, type Screen, type ScreenInput } from "./sources";

  interface Props {
    session: Session;
    source: Source;
  }

  let { session, source }: Props = $props();

  let found = $state.raw<readonly Screen[] | null>(null);
  let failed = $state(false);
  const rows = $derived(screenRows(source.inputs.screens, found));

  // Read once when it is opened: the id is all it depends on
  const id = $derived(source.id);
  $effect(() => {
    void session.client
      .get("/sources/{id}/inputs", { path: { id } })
      .then((list) => {
        found = list.screens;
        failed = false;
      })
      // Saved screens are still listed
      .catch(() => (failed = true));
  });

  const set = (input: ScreenInput): void =>
    writeSource(session, source, (s) => (s.inputs.screens = withScreen(s.inputs.screens, input)));
</script>

{#each rows as row (row.input.id)}
  <div class="screen">
    <Switch label={row.name} checked={row.input.enabled} onchange={(enabled) => set({ ...row.input, enabled })} />
    {#if !row.present}<span class="note">not connected</span>{/if}
    {#if row.input.enabled}
      <label class="note">
        Profile
        <select
          value={row.input.profile}
          onchange={(event) => set({ ...row.input, profile: event.currentTarget.value as ScreenInput["profile"] })}
        >
          <option value="video">Video</option>
          <option value="game">Game</option>
        </select>
      </label>
      <label class="note">
        Black bars
        <select
          value={row.input.black_bars.preset}
          onchange={(event) =>
            set({
              ...row.input,
              black_bars: {
                ...row.input.black_bars,
                preset: event.currentTarget.value as ScreenInput["black_bars"]["preset"],
              },
            })}
        >
          <option value="auto">Detect</option>
          <option value="off">Off</option>
          <option value="21:9">21:9</option>
          <option value="4:3">4:3</option>
        </select>
      </label>
    {/if}
  </div>
{:else}
  {#if found}<p class="note">No screen to capture.</p>{/if}
{/each}
{#if failed}
  <p class="note" role="status">Couldn't list the screens.</p>
{:else if !found}
  <p class="note">Looking for screens…</p>
{/if}

<style>
  .screen {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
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
</style>
