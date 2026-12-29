<!-- Add WLED: find it, check that it answers, and put it to use. -->
<script lang="ts">
  import { holdFocus } from "../../a11y/focus";
  import Pill from "../../components/Pill.svelte";
  import { readAdmin } from "../../devices/admin";
  import FindDevices from "../../devices/FindDevices.svelte";
  import { addressOf, stateOf } from "../../devices/providers";
  import { wledLights, type Candidate } from "../../zones/lights";
  import type { TaskProps } from "../registry";
  import Task from "../Task.svelte";
  import { ADD_WLED } from "../tasks";
  import * as wizard from "../wizard";

  let { session, onclose }: TaskProps = $props();

  // svelte-ignore state_referenced_locally
  const documents = session.providers;
  // svelte-ignore state_referenced_locally
  const live = session.live;

  const DRAFT = "add-wled-draft";
  const EMPTY = { provider: "" };
  let draft = $state.raw(wizard.load(DRAFT, EMPTY));
  const provider = $derived($documents.doc?.providers.find((p) => p.id === draft.provider));
  const status = $derived(provider && stateOf(provider, $live.status));

  function keep(id: string): void {
    draft = { provider: id };
    wizard.store(DRAFT, draft);
  }

  let lights = $state.raw<readonly Candidate[] | null>(null);
  let warnings = $state.raw<readonly string[]>([]);
  let reading = $state(false);
  let failed = $state("");

  async function check(id: string): Promise<void> {
    const rescue = holdFocus();
    reading = true;
    failed = "";
    try {
      const info = await readAdmin(session.client, id, "info");
      lights = wledLights(id, info);
      warnings = Array.isArray(info.warnings) ? info.warnings.filter((w): w is string => typeof w === "string") : [];
    } catch (cause) {
      lights = null;
      failed = (cause as Error).message;
    }
    reading = false;
    void rescue();
  }

  const id = $derived(provider?.id);
  $effect(() => {
    if (id) void check(id);
  });
</script>

<Task
  task="add-wled"
  steps={ADD_WLED}
  onfinish={() => keep("")}
  {onclose}
  answers={(step, forward) => {
    if (step === "zone") {
      return {
        primary: { label: "Create a zone", onclick: () => forward("create-zone") },
        secondary: { label: "Not now", onclick: () => forward() },
      };
    }
    // Finding it goes on by itself once a light was added
    return provider ? { primary: { label: "Continue", onclick: () => forward() } } : {};
  }}
>
  {#snippet children(step, forward)}
    {#if step === "find"}
      {#if provider}
        <p>{provider.name} ({addressOf(provider)}) is added. Continue with it, or add another one.</p>
      {:else}
        <p>It needs power, and to be on the same network as this controller.</p>
      {/if}
      <FindDevices
        {session}
        kinds={["wled"]}
        onadded={(made) => {
          keep(made);
          forward();
        }}
      />
    {:else if !provider}
      <p>That light isn't there any more. Go back and find it again.</p>
    {:else if step === "check"}
      <p>
        {provider.name}
        {#if status}<Pill label={status.label} status={status.pill} />{/if}
      </p>
      <div role="status">
        {#if reading}
          <p class="note">Asking it…</p>
        {:else if lights}
          <p>
            It answers, with {lights.length === 1 ? "one light" : `${lights.length} lights`}:
            {lights.map((light) => `${light.target.name} (${light.badges.slice(0, 2).join(", ")})`).join("; ")}.
          </p>
          {#each warnings as warning (warning)}<p class="note">{warning}</p>{/each}
        {:else if failed}
          <p class="problem">It doesn't answer: {failed}</p>
          <p class="note">You can go on, and look into it later in Devices.</p>
        {/if}
      </div>
      <button type="button" class="btn start" disabled={reading} onclick={() => void check(provider.id)}>
        Check again
      </button>
    {:else}
      <p>FOLO drives lights through zones: a set of lights and where they are in the room.</p>
    {/if}
  {/snippet}
</Task>

<style>
  .start {
    align-self: flex-start;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  .problem {
    color: var(--err-text);
  }
</style>
