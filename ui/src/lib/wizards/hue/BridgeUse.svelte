<!-- A bridge's entertainment areas, and taking them over from another app once that is confirmed. -->
<script lang="ts">
  import { onMount } from "svelte";

  import { holdFocus } from "../../a11y/focus";
  import type { Client } from "../../api/client";
  import ConfirmChange from "../../devices/ConfirmChange.svelte";
  import { askTakeOver, readAreas, readAreasSoon, takeOver, type Area } from "./usage";

  interface Props {
    client: Client;
    id: string;
    /** Just paired, so the node may still be connecting to it. */
    fresh?: boolean;
    /** Whether another app has the bridge, each time it is known. */
    onuse?: (taken: boolean) => void;
  }

  let { client, id, fresh = false, onuse }: Props = $props();

  let areas = $state.raw<readonly Area[] | null>(null);
  let summary = $state("");
  let error = $state("");
  let busy = $state(false);
  /** The one button that is always there. */
  let again = $state<HTMLElement>();

  const taken = $derived((areas ?? []).filter((a) => a.taken));

  async function attempt(action: () => Promise<void>): Promise<void> {
    if (busy) return;
    const rescue = holdFocus();
    busy = true;
    error = "";
    try {
      await action();
    } catch (cause) {
      error = cause instanceof Error ? cause.message : String(cause);
    }
    busy = false;
    void rescue(() => again);
  }

  async function read(): Promise<void> {
    areas = await (fresh ? readAreasSoon(client, id) : readAreas(client, id));
    onuse?.(areas.some((a) => a.taken));
  }

  onMount(() => void attempt(read));

  const ask = () => attempt(async () => void (summary = await askTakeOver(client, id)));
  const confirm = () =>
    attempt(async () => {
      summary = "";
      await takeOver(client, id);
      await read();
    });
</script>

<div class="use">
  <p class="note" role="status">{busy ? "Asking the bridge…" : ""}</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if taken.length}
    <p>
      Another app is streaming to {taken.map((a) => `“${a.name}”`).join(", ")}. A bridge takes one stream at a time, so
      FOLO can't light its lights until that app stops.
    </p>
    {#if summary}
      <ConfirmChange
        {summary}
        {busy}
        confirm="Take over"
        onconfirm={() => void confirm()}
        oncancel={() => (summary = "")}
      />
    {:else}
      <button type="button" class="btn danger" disabled={busy} onclick={() => void ask()}>Take over…</button>
    {/if}
  {:else if areas}
    <p>No other app is using this bridge.</p>
  {/if}
  {#if areas?.length}
    <ul>
      {#each areas as area (area.id)}
        <li>
          {area.name}
          <span class="note">
            {area.lights.length} light{area.lights.length === 1 ? "" : "s"}{area.taken
              ? " · in use by another app"
              : ""}
          </span>
        </li>
      {/each}
    </ul>
  {/if}
  <button type="button" class="btn" bind:this={again} disabled={busy} onclick={() => void attempt(read)}>
    Check again
  </button>
</div>

<style>
  .use {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
  }

  ul {
    margin: 0;
    padding-left: 18px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .error {
    color: var(--err-text);
  }
</style>
