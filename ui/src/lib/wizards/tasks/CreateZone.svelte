<!-- Create a zone: type, name, lights, where they are, a test, and a scene (docs/architecture/ui.md#zone-setup). -->
<script lang="ts">
  import { holdFocus } from "../../a11y/focus";
  import Row from "../../components/Row.svelte";
  import ConfirmChange from "../../devices/ConfirmChange.svelte";
  import AddLights from "../../zones/AddLights.svelte";
  import { activate, BOUNDS, newZone, TYPES, type ZoneType } from "../../zones/draft";
  import { layOut, type Candidate } from "../../zones/lights";
  import Placement from "../../zones/Placement.svelte";
  import TestPatterns from "../../zones/TestPatterns.svelte";
  import { BUILT, type TaskProps } from "../registry";
  import ScenePicker from "../ScenePicker.svelte";
  import Task from "../Task.svelte";
  import { CREATE_ZONE, taskHref, TASKS } from "../tasks";
  import * as wizard from "../wizard";

  let { session, onclose }: TaskProps = $props();

  // svelte-ignore state_referenced_locally
  const zones = session.zones;
  // svelte-ignore state_referenced_locally
  const documents = session.providers;

  /** What brings in lights, for a controller that has none. */
  const firsts = (["add-wled", "pair-hue"] as const).filter((id) => BUILT[id]);

  const DRAFT = "create-zone-draft";
  /** `zone` is the id once it is made; until then nothing is saved on the controller. */
  const EMPTY = { type: "music", name: "", lights: [] as Candidate[], zone: "" };
  let draft = $state.raw(wizard.load(DRAFT, EMPTY));
  let busy = $state(false);
  let problem = $state("");
  let conflicts = $state.raw<string[]>([]);
  let task = $state<{ restart: () => void }>();

  const all = $derived($zones.doc?.zones ?? []);
  const zone = $derived(all.find((z) => z.id === draft.zone));
  const nameOf = (id: string): string => all.find((z) => z.id === id)?.name ?? id;

  function keep(change: Partial<typeof draft>): void {
    draft = { ...draft, ...change };
    wizard.store(DRAFT, draft);
  }

  async function attempt(what: string, action: () => Promise<void>): Promise<void> {
    const rescue = holdFocus();
    busy = true;
    problem = "";
    try {
      await action();
    } catch (cause) {
      problem = `${what}: ${(cause as Error).message}`;
    }
    busy = false;
    void rescue();
  }

  const create = (forward: () => void): Promise<void> =>
    attempt("Couldn't create the zone", async () => {
      const body = newZone(draft.name, draft.type as ZoneType, layOut(draft.lights, BOUNDS));
      const made = await session.run((client) => client.post("/zones", { body }));
      keep({ zone: made.id });
      forward();
    });

  const turnOn = (takeOver: boolean, forward: () => void): Promise<void> =>
    attempt("Couldn't turn it on", async () => {
      conflicts = await session.run((client) => activate(client, draft.zone, takeOver));
      if (!conflicts.length) forward();
    });

  const saveAndGo = (forward: () => void): Promise<void> =>
    attempt("Couldn't save it", async () => {
      if (!(await session.zones.flush())) throw new Error("the controller didn't take it");
      forward();
    });
</script>

<Task
  bind:this={task}
  task="create-zone"
  steps={CREATE_ZONE}
  {problem}
  onfinish={() => keep(EMPTY)}
  {onclose}
  answers={(step, forward) => {
    const go = (): void => forward();
    if (step === "type") return { primary: { label: "Continue", onclick: go } };
    if (step === "name") return { primary: { label: "Continue", onclick: go, disabled: !draft.name.trim() } };
    if (step === "lights") {
      return {
        primary: { label: "Create the zone", onclick: () => void create(go), disabled: busy || !draft.lights.length },
      };
    }
    if (!zone) {
      return {
        primary: {
          label: "Start over",
          onclick: () => {
            keep(EMPTY);
            task?.restart();
          },
        },
      };
    }
    if (step === "place") return { primary: { label: "Continue", onclick: () => void saveAndGo(go), disabled: busy } };
    if (step === "on" && !zone.active) {
      return { primary: { label: "Turn it on", onclick: () => void turnOn(false, go), disabled: busy } };
    }
    return { primary: { label: step === "scene" ? "Finish" : "Continue", onclick: go, disabled: busy } };
  }}
>
  {#snippet children(step, forward)}
    {#if step === "type"}
      {#each TYPES as [id, name, about] (id)}
        <Row selected={draft.type === id} onclick={() => keep({ type: id })}>
          <span class="choice"><strong>{name}</strong><span class="note">{about}</span></span>
        </Row>
      {/each}
    {:else if step === "name"}
      <input
        aria-label="Zone name"
        placeholder="Living room"
        maxlength="64"
        value={draft.name}
        oninput={(event) => keep({ name: event.currentTarget.value })}
        onkeydown={(event) => {
          if (event.key === "Enter" && draft.name.trim()) forward();
        }}
      />
    {:else if step === "lights"}
      {#if !$documents.doc?.providers.some((p) => p.enabled) && firsts.length}
        <p>
          {#each firsts as id, i (id)}{i ? " or " : ""}<a class="link" href={taskHref(id)}>{TASKS[id].name}</a>{/each} first.
          This wizard keeps its place.
        </p>
      {/if}
      <AddLights
        client={session.client}
        providers={$documents.doc?.providers ?? []}
        chosen={draft.lights}
        onchange={(lights) => keep({ lights })}
      />
    {:else if !zone}
      <p>That zone isn't there any more.</p>
    {:else if step === "place"}
      <p class="note">The room from above. Drag each light to where it is.</p>
      <Placement {session} {zone} />
    {:else if step === "test"}
      <TestPatterns {session} {zone} />
    {:else if step === "on"}
      {#if zone.active}
        <p>{zone.name} is on.</p>
      {:else}
        <p>While it is on, FOLO drives its lights. Other apps can't use them then.</p>
      {/if}
      {#if conflicts.length}
        <ConfirmChange
          summary={`${conflicts.map(nameOf).join(", ")} drives some of these lights. Turning this zone on turns ${conflicts.length === 1 ? "it" : "them"} off.`}
          confirm="Take over"
          {busy}
          onconfirm={() => void turnOn(true, forward)}
          oncancel={() => (conflicts = [])}
        />
      {/if}
    {:else}
      <ScenePicker {session} {zone} />
    {/if}
  {/snippet}
</Task>

<style>
  .choice {
    display: flex;
    flex-direction: column;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }

  input {
    min-height: 48px;
    padding: 4px 10px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }
</style>
