<!--
  Whether other devices may reach FOLO, and by which extra names (ADR-0009 D1,
  ADR-0044 D8). The names count at once, the switch after a restart.
-->
<script lang="ts">
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import Switch from "../components/Switch.svelte";
  import type { Session } from "../stores/session";
  import { toast } from "../stores/toasts";
  import { saveFailure, waitsForRestart, type SystemInfo } from "./clients";
  import {
    applyDraft,
    changes,
    cutsOff,
    difference,
    NO_DRAFT,
    readHosts,
    rebase,
    withDraft,
    type Draft,
  } from "./remote";

  interface Props {
    session: Session;
    system: SystemInfo;
    /** Whether this browser needs no key, so that switching off doesn't shut it out. */
    local: boolean;
  }

  let { session, system, local }: Props = $props();

  let draft = $state.raw<Draft>(NO_DRAFT);
  /** The setting the draft was made on, which stays put while the person edits. */
  let started = $state.raw<SystemInfo | null>(null);
  /** What somebody else changed meanwhile. */
  let moved = $state.raw<readonly string[]>([]);
  let busy = $state(false);
  let failed = $state("");

  const from = $derived(started ?? system);
  const base = $derived(from.remote_access);
  const wanted = $derived(withDraft(base, draft));
  const typed = $derived(draft.hosts ?? base.allowed_hosts.join("\n"));
  const bad = $derived(draft.hosts === null ? [] : readHosts(draft.hosts).bad);
  const changed = $derived(changes(base, draft));
  const risky = $derived(cutsOff(base, wanted, { hostname: location.hostname, local }));

  function edit(change: Partial<Draft>): void {
    started ??= system;
    draft = { ...draft, ...change };
  }

  function reset(): void {
    draft = NO_DRAFT;
    started = null;
    moved = [];
  }

  async function apply(): Promise<void> {
    // Only remote access is this form's: the rest is as the node has it now
    const { start_at_sign_in, service } = system;
    const mine = { ...from, start_at_sign_in, service };
    busy = true;
    failed = "";
    try {
      const result = await applyDraft(session.client, mine, draft);
      if ("moved" in result) {
        // Shown, not sent: the person decides again, on what holds now
        const latest = result.moved.remote_access;
        moved = difference(mine.remote_access, latest);
        draft = rebase(mine.remote_access, latest, draft);
        started = result.moved;
      } else {
        reset();
        toast(waitsForRestart(result.saved) ? "Saved. Restart FOLO to apply it" : "Saved");
      }
    } catch (cause) {
      failed = saveFailure(cause);
    } finally {
      await session.refresh();
      busy = false;
    }
  }
</script>

{#if waitsForRestart(system)}
  <p class="warning" role="status">
    Remote access is turned {system.remote_access.enabled ? "on" : "off"} once FOLO restarts. Until then it stays
    {system.remote_access.enabled ? "off" : "on"}.
  </p>
{/if}

<Switch
  label="Other devices on this network may use FOLO"
  bind:checked={() => wanted.enabled, (enabled) => edit({ enabled })}
/>
<p class="note">
  Only devices with a key, and only from the local network. The connection isn't encrypted: someone who can watch your
  network's traffic could read a key.
</p>

<label>
  <span>Other names for this computer</span>
  <textarea
    class="mono"
    rows="3"
    placeholder="lights.example"
    autocapitalize="off"
    autocomplete="off"
    spellcheck="false"
    value={typed}
    oninput={(event) => edit({ hosts: event.currentTarget.value })}></textarea>
</label>
<p class="note">
  One a line, without http:// or a port. The computer's own name and its private addresses work without being listed.
</p>
{#if bad.length}
  <p class="warning" role="alert">Not a name or an address: {bad.join(", ")}</p>
{/if}

{#if moved.length}
  <div class="warning" role="alert">
    <p>Nothing was saved, because somebody else changed this while you did:</p>
    <ul>
      {#each moved as line (line)}<li>{line}</li>{/each}
    </ul>
    <p>
      {changed
        ? "Above is their setting with your change on it. Check it and apply again."
        : "Their setting is what you wanted, so there is nothing left to apply."}
    </p>
  </div>
{/if}
{#if changed && risky}
  <p class="warning">This can shut out the browser you are using now. You could only undo it from another one.</p>
{/if}
<div class="actions">
  <ConfirmButton
    label="Apply"
    confirm="Apply anyway?"
    needed={risky}
    danger={risky}
    disabled={busy || !changed || bad.length > 0}
    onconfirm={() => void apply()}
  />
  {#if started}
    <button type="button" class="btn" disabled={busy} onclick={reset}>Cancel</button>
  {/if}
</div>
{#if failed}<p class="warning" role="alert">{failed}</p>{/if}

<style>
  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  textarea {
    width: 100%;
    padding: 8px 10px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font-size: 12.5px;
    resize: vertical;
  }

  ul {
    margin: 4px 0;
    padding-left: 18px;
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .warning {
    color: var(--warn);
    font-size: 12.5px;
  }
</style>
