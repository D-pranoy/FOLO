<!-- The page the node serves: the header, the sections and the one that is open. -->
<script lang="ts">
  import { reduceTransparency, setReduceTransparency } from "./lib/appearance";
  import Panel from "./lib/components/Panel.svelte";
  import Pill from "./lib/components/Pill.svelte";
  import Switch from "./lib/components/Switch.svelte";
  import Toasts from "./lib/components/Toasts.svelte";
  import { toReaction, type Reaction } from "./lib/logic/reactions";
  import { routeHref, routeOf, ROUTES, subrouteOf } from "./lib/logic/routes";
  import Devices from "./lib/pages/Devices.svelte";
  import Home from "./lib/pages/Home.svelte";
  import Scenes from "./lib/pages/Scenes.svelte";
  import Sources from "./lib/pages/Sources.svelte";
  import System from "./lib/pages/System.svelte";
  import Zones from "./lib/pages/Zones.svelte";
  import { advanced, setAdvanced } from "./lib/stores/advanced";
  import { createSession } from "./lib/stores/session";
  import { toast } from "./lib/stores/toasts";
  import FirstRun from "./lib/wizards/FirstRun.svelte";
  import { BUILT } from "./lib/wizards/registry";
  import TaskLinks from "./lib/wizards/TaskLinks.svelte";
  import { fits, taskHref, taskOf, TASKS, type TaskId } from "./lib/wizards/tasks";

  const session = createSession({
    onNotice: ({ reason }) =>
      toast(reason === "restarted" ? "Reloaded: the controller restarted" : "Reloaded: changed elsewhere"),
  });
  const { app, live, saveState } = session;

  const SECTIONS = { zones: Zones, sources: Sources, devices: Devices, system: System };
  let route = $state(routeOf(location.hash));
  let subroute = $state(subrouteOf(location.hash));
  let firstRun = $state<FirstRun>();
  // Until the first run has said otherwise: no section and no task is there
  // before the photosensitivity warning is answered, whatever the address says
  let settingUp = $state(true);
  let warned = $state(false);
  let task = $state(taskOf(location.hash));
  const Task = $derived(warned && task && fits(task, $app.info?.role) ? BUILT[task] : undefined);

  /** Back to the first run, which kept its place, or to the task's section. */
  function closeTask(next?: TaskId): void {
    location.hash = next ? taskHref(next) : routeHref(settingUp || !task ? "home" : TASKS[task].section);
  }
  // The zone Home and Scenes show, kept while another section is open
  let picked = $state("");

  /** Sources that ask to join, on any page: a request lasts 10 minutes. */
  const asking = $derived(Object.values($live.status?.sources ?? {}).filter((s) => s.state === "pending").length);

  let reduce = $state(reduceTransparency());
  let palettes = $state.raw<ReadonlyMap<string, readonly string[]>>(new Map());

  $effect(() => {
    session.start();
    return () => session.stop();
  });

  let reactions = $state.raw<readonly Reaction[]>([]);

  let asked = false;
  $effect(() => {
    if (!$app.loaded || asked) return;
    asked = true;
    void session.client
      .get("/library/items", { query: { type: "palettes" } })
      .then((items) => {
        palettes = new Map(
          items.map((entry) => {
            const item = entry.item as unknown as { name: string; colors: string[] };
            return [item.name, item.colors] as const;
          }),
        );
      })
      // Without them new segments take a plain violet
      .catch(() => undefined);
    void session.client
      .get("/library/items", { query: { type: "reactions" } })
      .then((items) => {
        reactions = items.map((entry) => toReaction(entry.item));
      })
      .catch(() => toast("Couldn't load the reactive presets"));
  });
</script>

<svelte:window
  onhashchange={() => {
    route = routeOf(location.hash);
    subroute = subrouteOf(location.hash);
    task = taskOf(location.hash);
  }}
/>

<main>
  <header>
    <h1>FOLO</h1>
    <span class="pills">
      {#if $app.loaded && $live.state !== "online"}
        <Pill label="Offline" status="err" />
      {/if}
      {#if asking && !settingUp && !Task && route !== "sources"}
        <a href={routeHref("sources")}>
          <Pill label={asking === 1 ? "A source asks to join" : `${asking} sources ask to join`} status="warn" />
        </a>
      {/if}
      {#if $saveState === "failed"}
        <Pill label="Save failed" status="err" />
        <button type="button" class="btn" onclick={() => void session.retry()}>Retry</button>
      {:else if $saveState === "unsaved"}
        <Pill label="Unsaved" status="warn" />
      {/if}
    </span>
  </header>

  {#if $app.loaded}
    <FirstRun bind:this={firstRun} bind:open={settingUp} bind:warned {session} paused={!!Task} />
  {/if}

  <!-- A wizard has the page to itself -->
  <nav aria-label="Sections" hidden={($app.loaded && settingUp) || !!Task}>
    {#each ROUTES as [id, name] (id)}
      <a class="btn" href={routeHref(id)} aria-current={route === id ? "page" : undefined}>{name}</a>
    {/each}
    <span class="advanced"><Switch label="Advanced" checked={$advanced} onchange={setAdvanced} /></span>
  </nav>

  {#if !$app.loaded}
    <Panel>
      <p>{$app.error ? `Can't reach FOLO (${$app.error.message}). Trying again…` : "Connecting…"}</p>
    </Panel>
  {:else if Task}
    <Task {session} onclose={closeTask} />
  {:else if settingUp}
    <!-- Nothing else until it is done or skipped -->
  {:else if route === "home"}
    <Home {session} {palettes} {reactions} bind:picked />
  {:else if route === "scenes"}
    <Scenes {session} {palettes} {reactions} editing={subroute === "edit"} bind:picked />
  {:else}
    {const Section = $derived(SECTIONS[route])}
    <TaskLinks section={route} role={$app.info?.role} />
    <Section {session} advanced={$advanced} />
  {/if}

  <footer>
    <Switch label="Reduce transparency" bind:checked={reduce} onchange={setReduceTransparency} />
    <a href="./gallery.html">Component gallery</a>
    {#if $app.loaded && !settingUp && !Task}
      <button type="button" class="btn" onclick={() => firstRun?.resume()}>Open setup</button>
    {/if}
  </footer>
</main>
<Toasts />

<style>
  main {
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-width: 980px;
    margin: 0 auto;
    padding: 20px 16px 90px;
  }

  header,
  nav,
  footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 14px;
  }

  nav {
    gap: 8px;
  }

  nav[hidden] {
    display: none;
  }

  nav a {
    display: inline-flex;
    align-items: center;
    text-decoration: none;
  }

  nav a[aria-current="page"] {
    border-color: var(--accent);
  }

  .advanced {
    margin-left: auto;
  }

  h1 {
    font-size: 18px;
  }

  .pills {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    margin-left: auto;
  }
</style>
