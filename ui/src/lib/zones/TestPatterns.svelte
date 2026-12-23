<!-- Identify, sweep and positions on the real lights, only after a confirmation. -->
<script lang="ts">
  import type { Zone } from "../api/types";
  import ConfirmChange from "../devices/ConfirmChange.svelte";
  import type { Session } from "../stores/session";
  import { createPatterns, type PatternState } from "./patterns";

  let { session, zone }: { session: Session; zone: Zone } = $props();

  let now = $state.raw<PatternState>({ allowed: false, live: false, error: "" });
  let asking = $state(false);
  // svelte-ignore state_referenced_locally
  const patterns = createPatterns(session.client, zone.id, (next) => (now = next));
  // Leaving the step ends the confirmation
  $effect(() => patterns.revoke);

  /** The node tests what it holds, so pending edits are saved first. */
  async function saved(run: () => Promise<unknown>): Promise<void> {
    if (await session.zones.flush()) await run();
  }
</script>

{#if !now.allowed}
  {#if asking}
    <ConfirmChange
      summary="Test patterns light the real lights of this zone: white pulses, a moving white dot, or colours by position. Anything sensitive to flashing light should look away."
      confirm="Light them"
      onconfirm={() => ((asking = false), patterns.allow())}
      oncancel={() => (asking = false)}
    />
  {:else}
    <button type="button" class="btn" onclick={() => (asking = true)}>Test on the lights…</button>
  {/if}
{:else}
  {#if now.error}<p class="error" role="alert">{now.error}</p>{/if}
  <div class="row">
    <button
      type="button"
      class="btn"
      aria-pressed={now.live}
      onclick={() => (now.live ? patterns.hide() : void saved(patterns.show))}
    >
      {now.live ? "Stop showing positions" : "Show positions on the lights"}
    </button>
    <button type="button" class="btn" onclick={() => void saved(() => patterns.run("identify"))}>Identify all</button>
    <button type="button" class="btn" onclick={() => void saved(() => patterns.run("sweep"))}>Sweep all</button>
    <button type="button" class="btn" onclick={() => patterns.revoke()}>Done testing</button>
  </div>
  <p class="note">Positions: red grows to the right, green to the front, blue upwards. A pattern ends by itself.</p>
  {#each zone.targets as light (light.id)}
    <div class="row">
      <span>{light.name}</span>
      <button type="button" class="btn" onclick={() => void saved(() => patterns.run("identify", light.id))}>
        Identify
      </button>
      <button type="button" class="btn" onclick={() => void saved(() => patterns.run("sweep", light.id))}>Sweep</button>
    </div>
  {/each}
{/if}

<style>
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .error {
    color: var(--err-text);
  }
</style>
