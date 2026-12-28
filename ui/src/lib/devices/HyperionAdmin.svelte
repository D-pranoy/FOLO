<!-- Hyperion: instance, priorities, components, source, brightness, token and its own UI. -->
<script lang="ts">
  import type { Client } from "../api/client";
  import { hyperion, list, number, text, webLink } from "./admin";
  import ConfirmChange from "./ConfirmChange.svelte";
  import { createAdmin, type AdminState } from "./run";

  let { client, id }: { client: Client; id: string } = $props();

  let admin = $state.raw<AdminState>({ values: {}, pending: null, busy: true, error: "", note: "" });
  const READS = ["instances", "priorities", "components", "brightness", "token", "ui"];
  // svelte-ignore state_referenced_locally
  const actions = createAdmin(client, id, READS, (next) => (admin = next));
  $effect(() => void actions.load());

  const instances = $derived(list(admin.values.instances?.instances));
  const priorities = $derived(list(admin.values.priorities?.priorities));
  const components = $derived(list(admin.values.components?.components));
  const switchable = $derived(
    Array.isArray(admin.values.components?.switchable) ? admin.values.components.switchable.map(text) : [],
  );
  const current = $derived(
    typeof admin.values.brightness?.brightness === "number" ? admin.values.brightness.brightness : null,
  );
  const link = $derived(webLink(admin.values.ui?.url));

  const instance = $derived(number(admin.values.instances?.selected));

  let picked = $state<number>();
  let brightness = $state<number>();
  let token = $state("");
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
  <p class="note" role="status">{admin.busy ? "Asking Hyperion…" : admin.note}</p>

  {#if instances.length}
    <label>
      <span>Instance</span>
      <select bind:value={() => String(picked ?? instance), (v) => (picked = Number(v))}>
        {#each instances as instance (number(instance.instance))}
          <option value={String(number(instance.instance))} disabled={instance.running !== true}>
            {text(instance.name)}
          </option>
        {/each}
      </select>
      <!-- A list asks nothing by itself: by keyboard every arrow key changes it -->
      <button
        type="button"
        class="btn"
        disabled={picked === undefined || picked === instance}
        onclick={() => actions.ask(hyperion.instance(picked ?? instance))}
      >
        Switch
      </button>
    </label>
  {/if}

  <h4>Priorities</h4>
  {#each priorities as entry (number(entry.priority))}
    <div class="row">
      <span>{number(entry.priority)} · {text(entry.component)} · {text(entry.origin)}</span>
      {#if entry.visible === true}<span class="note">shown now</span>{/if}
      <button type="button" class="btn" onclick={() => actions.ask(hyperion.source(number(entry.priority)))}>
        Pin
      </button>
      {#if number(entry.priority) >= 1 && number(entry.priority) <= 253}
        <button type="button" class="btn danger" onclick={() => actions.ask(hyperion.clear(number(entry.priority)))}>
          Clear
        </button>
      {/if}
    </div>
  {/each}
  <div class="row">
    <button type="button" class="btn" onclick={() => actions.ask(hyperion.source(null))}>Automatic source</button>
    <button type="button" class="btn danger" onclick={() => actions.ask(hyperion.clear(-1))}>Clear all</button>
  </div>

  <h4>Components</h4>
  <div class="row">
    {#each components.filter((c) => switchable.includes(text(c.name))) as component (text(component.name))}
      <button
        type="button"
        class="btn"
        aria-pressed={component.enabled === true}
        onclick={() => actions.ask(hyperion.component(text(component.name), component.enabled !== true))}
      >
        {text(component.name)}: {component.enabled === true ? "on" : "off"}
      </button>
    {/each}
  </div>

  <label>
    <span>Brightness (0–100)</span>
    <input type="number" min="0" max="100" bind:value={() => brightness ?? current ?? 100, (v) => (brightness = v)} />
    <button
      type="button"
      class="btn"
      disabled={brightness === undefined || brightness === current}
      onclick={() => actions.ask(hyperion.brightness(current, brightness ?? 100))}
    >
      Set
    </button>
  </label>

  {#if admin.values.token?.required === true}
    <form
      class="row"
      onsubmit={(event) => {
        event.preventDefault();
        // The token goes in the body only, and never into the summary
        actions.ask({ action: "token", body: { token }, summary: "Log in to Hyperion with this token." });
        token = "";
      }}
    >
      <input type="password" aria-label="API token" autocomplete="off" placeholder="API token" bind:value={token} />
      <button type="submit" class="btn" disabled={token.length < 36}>Log in</button>
      <span class="note">
        {admin.values.token.configured === true ? "A token is in use." : "Hyperion asks for one."}
      </span>
    </form>
  {/if}

  {#if link}<a class="link" href={link} target="_blank" rel="noreferrer noopener">Open Hyperion's own page</a>{/if}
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

  input,
  select {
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
    input,
    select {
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

  .error {
    color: var(--err-text);
  }
</style>
