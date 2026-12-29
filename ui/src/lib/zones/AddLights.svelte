<!-- Lights from every provider, with what each can do. -->
<script lang="ts">
  import type { Client } from "../api/client";
  import type { ProviderInstance } from "../api/types";
  import { changeAdmin, list, number, readAdmin, record, text } from "../devices/admin";
  import { KIND_NAMES } from "../devices/providers";
  import { clash, hueLights, hyperionLight, wledLights, type Candidate, type Target } from "./lights";

  interface Props {
    client: Client;
    providers: readonly ProviderInstance[];
    chosen: readonly Candidate[];
    /** The lights the zone already has. */
    taken?: readonly Target[];
    onchange: (chosen: Candidate[]) => void;
  }

  let { client, providers, chosen, taken = [], onchange }: Props = $props();

  let found = $state.raw<Record<string, readonly Candidate[]>>({});
  let areas = $state.raw<Record<string, readonly { id: string; name: string }[]>>({});
  let instances = $state.raw<Record<string, readonly { number: number; name: string }[]>>({});
  let errors = $state.raw<Record<string, string>>({});
  let busy = $state("");
  let counts = $state<Record<string, number>>({});
  let refused = $state("");

  async function look(provider: ProviderInstance, ask: () => Promise<void>): Promise<void> {
    busy = provider.id;
    errors = { ...errors, [provider.id]: "" };
    try {
      await ask();
    } catch (cause) {
      errors = { ...errors, [provider.id]: (cause as Error).message };
    }
    busy = "";
  }

  const wled = (p: ProviderInstance) => async () => {
    const lights = wledLights(p.id, await readAdmin(client, p.id, "info"));
    found = { ...found, [p.id]: lights };
  };

  const hyperion = (p: ProviderInstance) => async () => {
    const answer = await readAdmin(client, p.id, "instances");
    const running = list(answer.instances)
      .filter((i) => i.running === true)
      .map((i) => ({ number: number(i.instance), name: text(i.name) }));
    instances = { ...instances, [p.id]: running };
  };

  const hue = (p: ProviderInstance) => async () => {
    const answer = await readAdmin(client, p.id, "entertainment");
    areas = { ...areas, [p.id]: list(answer.areas).map((a) => ({ id: text(a.id), name: text(a.name) })) };
  };

  const importArea = (p: ProviderInstance, area: string) =>
    look(p, async () => {
      // A dry run: the bridge isn't written to
      const answer = await changeAdmin(client, p.id, "zone_sync", {
        mode: "import",
        configuration_id: area,
        dry_run: true,
      });
      found = { ...found, [p.id]: hueLights(record(answer)) };
    });

  const isChosen = (light: Candidate): boolean =>
    chosen.some(
      (c) => c.target.id === light.target.id && c.target.provider.instance === light.target.provider.instance,
    );

  const isTaken = (light: Candidate): boolean =>
    taken.some((t) => t.id === light.target.id && t.provider.instance === light.target.provider.instance);

  function toggle(light: Candidate): void {
    refused = "";
    if (isChosen(light)) {
      onchange(chosen.filter((c) => c.target.id !== light.target.id));
      return;
    }
    const why = clash([...taken, ...chosen.map((c) => c.target)], light.target);
    if (why) refused = why;
    else onchange([...chosen, light]);
  }
</script>

{#snippet lights(offered: readonly Candidate[])}
  {#each offered as light (light.target.id)}
    <label class="row">
      <input
        type="checkbox"
        checked={isChosen(light) || isTaken(light)}
        disabled={isTaken(light)}
        onclick={(e) => (e.preventDefault(), toggle(light))}
      />
      <span>{light.target.name}</span>
      {#each light.badges as badge (badge)}
        <span class="badge">{badge}</span>
      {/each}
      {#if isTaken(light)}<span class="note">In this zone</span>{/if}
    </label>
  {/each}
{/snippet}

<p class="note" role="status">{chosen.length} chosen</p>
{#if refused}<p class="error" role="alert">{refused}</p>{/if}
{#if !providers.length}<p class="note">Add a device on the Devices page first.</p>{/if}

{#each providers.filter((p) => p.enabled) as provider (provider.id)}
  <section>
    <h3>{provider.name} <span class="note">{KIND_NAMES[provider.kind]}</span></h3>
    <button
      type="button"
      class="btn"
      disabled={busy === provider.id}
      onclick={() =>
        void look(
          provider,
          provider.kind === "wled" ? wled(provider) : provider.kind === "hue" ? hue(provider) : hyperion(provider),
        )}
    >
      {provider.kind === "hue" ? "Show areas" : "Show lights"}
    </button>
    {#if errors[provider.id]}<p class="error" role="alert">{errors[provider.id]}</p>{/if}
    {#each areas[provider.id] ?? [] as area (area.id)}
      <button type="button" class="btn" onclick={() => void importArea(provider, area.id)}>
        Lights of {area.name}
      </button>
    {/each}
    {#each instances[provider.id] ?? [] as instance (instance.number)}
      {const key = $derived(`${provider.id}/${instance.number}`)}
      <label class="row">
        <span>{instance.name}: how many LEDs?</span>
        <input type="number" min="1" max="2000" bind:value={counts[key]} />
        <button
          type="button"
          class="btn"
          disabled={!(counts[key] && counts[key] >= 1 && counts[key] <= 2000)}
          onclick={() =>
            toggle(hyperionLight(provider.id, instance.number, instance.name, Math.round(counts[key] ?? 1)))}
        >
          {isChosen(hyperionLight(provider.id, instance.number, instance.name, 1)) ? "Remove" : "Add"}
        </button>
      </label>
    {/each}
    {@render lights(found[provider.id] ?? [])}
  </section>
{/each}

<style>
  section {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
  }

  h3 {
    font-size: 13px;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    min-height: 48px;
  }

  input[type="number"] {
    width: 96px;
    min-height: 40px;
    padding: 4px 8px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }

  .badge {
    padding: 2px 8px;
    border: 1px solid var(--line-2);
    border-radius: 999px;
    color: var(--muted);
    font-size: 12px;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
    font-weight: 400;
  }

  .error {
    color: var(--err-text);
  }
</style>
