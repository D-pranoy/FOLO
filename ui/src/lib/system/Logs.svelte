<!-- The newest lines of the node's log. Read on demand, so nothing runs while the page rests. -->
<script lang="ts">
  import Segmented from "../components/Segmented.svelte";
  import type { Session } from "../stores/session";
  import { filterLines, LEVELS, LINE_COUNTS, logTime, type Level, type LogLine } from "./system";

  interface Props {
    session: Session;
  }

  let { session }: Props = $props();

  let lines = $state.raw<readonly LogLine[]>([]);
  let count = $state<number>(LINE_COUNTS[0]);
  let least = $state<Level>("info");
  let search = $state("");
  let failed = $state("");
  let loading = $state(false);
  let asked = 0;

  async function read(): Promise<void> {
    const mine = ++asked;
    loading = true;
    try {
      const answer = await session.client.get("/system/logs", { query: { lines: count } });
      if (mine !== asked) return;
      lines = answer.lines;
      failed = "";
    } catch (cause) {
      if (mine === asked) failed = (cause as Error).message;
    } finally {
      if (mine === asked) loading = false;
    }
  }

  $effect(() => {
    void read();
  });

  // Newest first, so the latest is in view without scrolling
  const shown = $derived(filterLines(lines, least, search).reverse());
</script>

<Segmented label="Lowest level shown" options={[...LEVELS]} bind:value={() => least, (v) => (least = v as Level)} />
<div class="controls">
  <input type="search" aria-label="Search the log" placeholder="Search" bind:value={search} />
  <label class="note">
    Lines
    <select
      value={String(count)}
      onchange={(event) => {
        count = Number(event.currentTarget.value);
        void read();
      }}
    >
      {#each LINE_COUNTS as option (option)}
        <option value={String(option)}>{option}</option>
      {/each}
    </select>
  </label>
  <button type="button" class="btn" disabled={loading} onclick={() => void read()}>Refresh</button>
</div>

{#if failed}
  <p class="note" role="alert">Couldn't read the log: {failed}</p>
{/if}
<!-- svelte-ignore a11y_no_noninteractive_tabindex (so the keyboard can scroll it) -->
<ol tabindex="0" aria-label="Log lines, newest first">
  {#each shown as line, i (i)}
    <li class={line.level}>
      <span class="note mono">{logTime(line.time_ms)}</span>
      <span class="level mono">{line.level}</span>
      <span class="note">{line.source}</span>
      <span class="message mono">{line.message}</span>
    </li>
  {:else}
    <li class="note">{loading ? "Reading the log…" : "No lines to show"}</li>
  {/each}
</ol>

<style>
  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  input,
  select {
    min-height: 40px;
    padding: 4px 8px;
    background: var(--glass-solid);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  input {
    flex: 1;
    min-width: 160px;
  }

  ol {
    max-height: 420px;
    margin: 0;
    padding: 8px 10px;
    overflow-y: auto;
    background: var(--well);
    border: 1px solid var(--line);
    border-radius: var(--radius-row);
    list-style: none;
  }

  li {
    display: flex;
    flex-wrap: wrap;
    gap: 0 8px;
    padding: 2px 0;
    font-size: 12px;
  }

  .note {
    color: var(--muted);
    font-size: 12px;
  }

  .message {
    overflow-wrap: anywhere;
  }

  .error .level {
    color: var(--err-text);
  }

  .warn .level {
    color: var(--warn);
  }
</style>
