<!--
  What the first run's steps do, but for its welcome, warning and codes. Each
  works on what the section of the same name edits, so nothing is asked twice.
-->
<script lang="ts" module>
  import type { StepId } from "./flows";

  const PAGES = ["role", "audio", "lights", "zone", "scene", "add", "inputs"] as const;
  export type PageId = (typeof PAGES)[number];

  export const hasPage = (step: StepId): step is PageId => (PAGES as readonly string[]).includes(step);
</script>

<script lang="ts">
  import Choice from "../components/Choice.svelte";
  import Pill from "../components/Pill.svelte";
  import Row from "../components/Row.svelte";
  import FindDevices from "../devices/FindDevices.svelte";
  import { KIND_NAMES, stateOf } from "../devices/providers";
  import AudioInput from "../panels/AudioInput.svelte";
  import ScreenInputs from "../sources/ScreenInputs.svelte";
  import { LOCAL } from "../sources/sources";
  import type { Session } from "../stores/session";
  import type { Source } from "../stores/source";
  import { startPairing, type PairingDraft } from "./hue/draft";
  import { BUILT } from "./registry";
  import ScenePicker from "./ScenePicker.svelte";
  import { fits, taskHref, TASKS, type TaskId } from "./tasks";

  interface Props {
    session: Session;
    page: PageId;
  }

  let { session, page }: Props = $props();

  // svelte-ignore state_referenced_locally
  const { app, zones, providers, sources, live } = session;

  /** Which job is being read about; choosing changes nothing here. */
  let job = $state<"controller" | "source">("controller");

  // The node's own engine, listed in the document only once something of it was saved
  let defaults = $state.raw<Source | undefined>(undefined);
  let noEngine = $state(false);
  $effect(() => {
    void session.client
      .get("/sources/{id}", { path: { id: LOCAL } })
      .then((source) => (defaults = source))
      .catch(() => (noEngine = true));
  });
  const local = $derived($sources.doc?.sources.find((s) => s.id === LOCAL) ?? defaults);

  const all = $derived($zones.doc?.zones ?? []);
  let picked = $state("");
  const zone = $derived(all.find((z) => z.id === picked) ?? all[0]);

  const pair = BUILT["pair-hue"]
    ? (from: Partial<PairingDraft>): void => {
        startPairing({ instance: "", ...from });
        location.hash = taskHref("pair-hue");
      }
    : undefined;
</script>

{#snippet task(id: TaskId)}
  {#if BUILT[id] && fits(id, $app.info?.role)}<a class="btn" href={taskHref(id)}>{TASKS[id].name}</a>{/if}
{/snippet}

{#snippet audio()}
  {#if local?.inputs}
    <AudioInput {session} source={local} startDrag={() => session.drag()} />
  {:else if noEngine}
    <p>This computer listens to nothing itself. Its sound comes from the sources you add.</p>
  {:else}
    <p class="note">Looking for inputs…</p>
  {/if}
{/snippet}

{#if page === "role"}
  <Row selected={job === "controller"} onclick={() => (job = "controller")}>
    <span class="choice">
      <strong>It drives the lights</strong>
      <span class="note">A controller. This is what it does now.</span>
    </span>
  </Row>
  <Row selected={job === "source"} onclick={() => (job = "source")}>
    <span class="choice">
      <strong>It sends its sound or screen to another computer</strong>
      <span class="note">A source. The other computer drives the lights.</span>
    </span>
  </Row>
  {#if job === "source"}
    <p role="status">
      Stop FOLO on this computer, and start it with <code>folo --role source</code>. Its setup then asks for the other
      computer. Or continue, and it stays a controller.
    </p>
  {/if}
{:else if page === "audio"}
  {@render audio()}
{:else if page === "lights"}
  {#each $providers.doc?.providers ?? [] as provider (provider.id)}
    {const status = $derived(stateOf(provider, $live.status))}
    <div class="row">
      <span>{provider.name} <span class="note">{KIND_NAMES[provider.kind]}</span></span>
      <!-- A bridge's error may say what to do, which a pill has no room for -->
      <Pill label={provider.kind === "hue" && status.pill === "err" ? "Error" : status.label} status={status.pill} />
      {#if pair && provider.kind === "hue" && provider.enabled && status.pill !== "ok"}
        <button
          type="button"
          class="btn"
          aria-label={`Pair ${provider.name}`}
          onclick={() => pair({ instance: provider.id })}
        >
          Pair
        </button>
      {/if}
    </div>
    {#if provider.kind === "hue" && status.pill === "err"}<p role="status">{status.label}</p>{/if}
  {/each}
  <FindDevices
    {session}
    kinds={["hyperion", "wled", "hue"]}
    onadded={() => undefined}
    {...pair ? { onpair: ({ id, name, address }) => pair({ bridge: { id, name, address } }) } : {}}
  />
{:else if page === "zone"}
  {#each all as each (each.id)}
    <div class="row">
      <span>
        {each.name}
        <span class="note">{each.targets.length} light{each.targets.length === 1 ? "" : "s"}</span>
      </span>
      <Pill label={each.active ? "On" : "Off"} status={each.active ? "ok" : "off"} />
    </div>
  {/each}
  <div class="row">{@render task("create-zone")}</div>
{:else if page === "scene"}
  {#if zone}
    {#if all.length > 1}
      <Choice
        label="Zone"
        options={all.map((z) => [z.id, z.name] as const)}
        value={zone.id}
        onchange={(id) => (picked = id)}
      />
    {/if}
    {#key zone.id}
      <ScenePicker {session} {zone} />
    {/key}
    <p>Or let its lights follow a screen:</p>
    <div class="row">{@render task("screen-sync")}</div>
  {:else}
    <p>A scene is what a zone plays. Go back to create a zone, or pick one later in Scenes.</p>
  {/if}
{:else if page === "add"}
  <div class="row">
    {@render task("add-source")}
    {@render task("add-device")}
  </div>
{:else}
  {@render audio()}
  <h3 class="section-label">Screens</h3>
  {#if local?.inputs}<ScreenInputs {session} source={local} />{/if}
{/if}

<style>
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }

  .row:empty {
    display: none;
  }

  a {
    display: inline-flex;
    align-items: center;
    min-height: 48px;
    text-decoration: none;
  }

  .choice {
    display: flex;
    flex-direction: column;
  }

  .note {
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
