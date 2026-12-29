<!-- WLED: information, power, brightness, name, segments, realtime settings and reboot. -->
<script lang="ts">
  import type { Client } from "../api/client";
  import { list, number, record, text, webLink, wled } from "./admin";
  import ConfirmChange from "./ConfirmChange.svelte";
  import { createAdmin, type AdminState } from "./run";

  let { client, id }: { client: Client; id: string } = $props();

  let admin = $state.raw<AdminState>({ values: {}, pending: null, busy: true, error: "", note: "" });
  // svelte-ignore state_referenced_locally
  const actions = createAdmin(client, id, ["info", "segments", "realtime"], (next) => (admin = next));
  $effect(() => void actions.load());

  const info = $derived(record(admin.values.info));
  const segments = $derived(list(record(admin.values.segments?.current).segments));
  const realtime = $derived(admin.values.realtime ?? {});
  const realtimeChanges = $derived(list(realtime.changes));
  const link = $derived(webLink(info.ui_url));
  const leds = $derived(number(record(info.leds).count));

  let bri = $state<number>();
  let name = $state<string>();
  let fresh = $state({ name: "", start: 0, stop: 0 });
</script>

<div class="admin">
  {#if admin.error}<p class="error" role="alert">{admin.error}</p>{/if}
  {#if admin.pending}
    <ConfirmChange
      summary={admin.pending.summary}
      busy={admin.busy}
      onconfirm={actions.confirm}
      oncancel={actions.cancel}
    />
  {/if}
  <p class="note" role="status">{admin.busy ? "Asking the device…" : admin.note}</p>

  {#if info.name !== undefined}
    <p class="note">{text(info.name)} · WLED {text(info.version)} · {leds} LEDs</p>
    {#each Array.isArray(info.warnings) ? info.warnings : [] as warning (warning)}
      <p class="warn">{text(warning)}</p>
    {/each}

    <div class="row">
      <button type="button" class="btn" onclick={() => actions.ask(wled.power(info.on !== true))}>
        {info.on === true ? "Turn off" : "Turn on"}
      </button>
      <button type="button" class="btn danger" onclick={() => actions.ask(wled.reboot())}>Restart device</button>
      {#if link}<a class="link" href={link} target="_blank" rel="noreferrer noopener">Open WLED's own page</a>{/if}
    </div>

    <label>
      <span>Brightness (0–255)</span>
      <input type="number" min="0" max="255" bind:value={() => bri ?? number(info.bri), (v) => (bri = v)} />
      <button
        type="button"
        class="btn"
        disabled={bri === undefined || bri === number(info.bri)}
        onclick={() => actions.ask(wled.brightness(number(info.bri), bri ?? 0))}
      >
        Set
      </button>
    </label>

    <label>
      <span>Name</span>
      <input type="text" maxlength="32" bind:value={() => name ?? text(info.name), (v) => (name = v)} />
      <button
        type="button"
        class="btn"
        disabled={!name?.trim() || name === info.name}
        onclick={() => actions.ask(wled.rename(text(info.name), (name ?? "").trim()))}
      >
        Rename
      </button>
    </label>

    <h4>Segments</h4>
    {#each segments as segment (number(segment.id))}
      <form
        class="row"
        onsubmit={(event) => {
          event.preventDefault();
          const data = new FormData(event.currentTarget);
          actions.ask(
            wled.editSegment(
              number(segment.id),
              Number(data.get("start")),
              Number(data.get("stop")),
              String(data.get("name")),
            ),
          );
        }}
      >
        <span>{number(segment.id)}</span>
        <input name="name" aria-label="Segment name" maxlength="32" value={text(segment.name)} />
        <input name="start" aria-label="First LED" type="number" min="0" max={leds} value={number(segment.start)} />
        <input
          name="stop"
          aria-label="LED after the last"
          type="number"
          min="1"
          max={leds}
          value={number(segment.stop)}
        />
        <button type="submit" class="btn">Change</button>
        <button type="button" class="btn danger" onclick={() => actions.ask(wled.deleteSegment(number(segment.id)))}>
          Delete
        </button>
      </form>
    {/each}
    <form
      class="row"
      onsubmit={(event) => {
        event.preventDefault();
        actions.ask(wled.createSegment(fresh.start, fresh.stop, fresh.name));
      }}
    >
      <input aria-label="New segment name" placeholder="New segment" maxlength="32" bind:value={fresh.name} />
      <input aria-label="New segment's first LED" type="number" min="0" max={leds} bind:value={fresh.start} />
      <input aria-label="LED after the new segment's last" type="number" min="1" max={leds} bind:value={fresh.stop} />
      <button type="submit" class="btn" disabled={fresh.stop <= fresh.start}>Add segment</button>
    </form>

    <h4>Realtime settings</h4>
    <p class="note">{text(realtime.summary)}</p>
    {#if realtimeChanges.length}
      <button
        type="button"
        class="btn"
        onclick={() => actions.ask({ action: "realtime", body: {}, summary: text(realtime.summary) })}
      >
        Fix
      </button>
    {/if}
  {/if}
  <button type="button" class="btn" disabled={admin.busy} onclick={() => void actions.load()}>Read again</button>
</div>

<style>
  .admin {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
  }

  .row,
  label {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  input {
    min-height: 40px;
    max-width: 180px;
    padding: 4px 8px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  input[type="number"] {
    max-width: 96px;
  }

  @media (pointer: coarse) {
    input {
      min-height: 48px;
    }
  }

  h4 {
    font-size: 13px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warn {
    color: var(--warn);
    font-size: 12.5px;
  }

  .error {
    color: var(--err-text);
  }
</style>
