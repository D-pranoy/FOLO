<!-- The page the node serves: the header, the sections and the one that is open. -->
<script lang="ts">
  import { askingSaid } from "./lib/a11y/announce";
  import { reduceTransparency, setReduceTransparency } from "./lib/appearance";
  import NavIcon from "./lib/components/NavIcon.svelte";
  import PageStart from "./lib/components/PageStart.svelte";
  import PageStatus from "./lib/components/PageStatus.svelte";
  import Panel from "./lib/components/Panel.svelte";
  import Pill from "./lib/components/Pill.svelte";
  import SheetHost from "./lib/components/SheetHost.svelte";
  import SkipLink from "./lib/components/SkipLink.svelte";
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
  import { phone } from "./lib/layout";
  import { createSession } from "./lib/stores/session";
  import { closeSheet, openSheets } from "./lib/stores/sheets";
  import { toast } from "./lib/stores/toasts";
  import { commitTyped } from "./lib/typing";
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

  /** The first run or a task wizard has the page to itself. */
  const alone = $derived(($app.loaded && settingUp) || !!Task);

  const here = $derived(
    Task && task ? TASKS[task].name : alone ? "Setup" : (ROUTES.find(([id]) => id === route)?.[1] ?? ""),
  );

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

  // A phone's layout has other places for the same fields: turning it rebuilds them
  $effect.pre(() => {
    void phone.current;
    commitTyped();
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
    // A menu's actions are those of the page it was opened on
    closeSheet();
    const next = routeOf(location.hash);
    // The bottom navigation is reached from anywhere on a page; the next one starts at its top
    const nextTask = taskOf(location.hash);
    if (next !== route || nextTask !== task) scrollTo(0, 0);
    route = next;
    subroute = subrouteOf(location.hash);
    task = nextTask;
  }}
/>

<SkipLink />
<div class={["shell", { solo: alone }]}>
  <header>
    <h1>FOLO</h1>
    <span class="pills">
      {#if $app.loaded && $live.state !== "online"}
        <Pill label="Offline" status="err" />
      {/if}
      {#if asking && !alone && route !== "sources"}
        <a class="link" href={routeHref("sources")}>
          <Pill label={askingSaid(asking)} status="warn" />
        </a>
      {/if}
      {#if $saveState === "failed"}
        <Pill label="Save failed" status="err" />
        <button type="button" class="btn" onclick={() => void session.retry()}>Retry</button>
      {:else if $saveState === "unsaved"}
        <Pill label="Unsaved" status="warn" />
      {/if}
      {#if !alone}
        <Switch label="Advanced" checked={$advanced} onchange={setAdvanced} />
      {/if}
    </span>
    <PageStatus connection={$live.state} save={$saveState} asking={alone ? 0 : asking} />
  </header>

  <!-- A wizard has the page to itself. A row, a column or the bottom bar, by width -->
  <nav aria-label="Sections" hidden={alone}>
    {#each ROUTES as [id, name] (id)}
      <a href={routeHref(id)} aria-current={route === id ? "page" : undefined}>
        <NavIcon route={id} />
        <span>{name}</span>
      </a>
    {/each}
  </nav>

  <main>
    {#if $app.loaded}
      <FirstRun bind:this={firstRun} bind:open={settingUp} bind:warned {session} paused={!!Task} />
    {/if}

    <PageStart name={here} away={alone} />
    {#if !$app.loaded}
      <Panel>
        <p role="status">{$app.error ? `Can't reach FOLO (${$app.error.message}). Trying again…` : "Connecting…"}</p>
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
      <a class="link" href="./gallery.html">Component gallery</a>
      {#if $app.loaded && !alone}
        <button type="button" class="btn" onclick={() => firstRun?.resume()}>Open setup</button>
      {/if}
    </footer>
  </main>
</div>
<SheetHost />
<Toasts quiet={$openSheets > 0} />

<style>
  .shell {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gap);
    align-items: start;
    max-width: 1960px;
    margin: 0 auto;
    padding: 20px max(16px, env(safe-area-inset-right, 0px)) calc(24px + var(--dock))
      max(16px, env(safe-area-inset-left, 0px));
  }

  main {
    display: flex;
    flex-direction: column;
    gap: var(--gap);
    min-width: 0;
  }

  header,
  footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gap);
  }

  h1 {
    font-size: 18px;
  }

  .pills {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    margin-left: auto;
  }

  nav {
    display: flex;
    gap: 4px;
    padding: 6px;
    background: var(--glass);
    border: 1px solid var(--glass-line);
    border-radius: var(--radius);
    box-shadow: var(--glass-shadow);
    -webkit-backdrop-filter: var(--glass-blur);
    backdrop-filter: var(--glass-blur);
  }

  nav[hidden] {
    display: none;
  }

  nav a {
    display: flex;
    flex: 1;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-width: 48px;
    min-height: 48px;
    padding: 4px 10px;
    border-radius: var(--radius-row);
    color: var(--muted);
    text-decoration: none;
  }

  nav a:hover,
  nav a:active {
    background: var(--hover);
    color: var(--text);
  }

  nav a[aria-current="page"] {
    background: var(--panel-3);
    box-shadow: inset 0 0 0 1px var(--accent);
    color: var(--text);
  }

  @media (max-width: 599.98px) {
    /* Darker than a panel, and its names in the text colour: anything may scroll past under it */
    nav {
      background: linear-gradient(var(--glass-over), var(--glass-over)), var(--glass);
      position: fixed;
      inset: auto 0 0;
      z-index: 10;
      gap: 2px;
      padding: 4px max(4px, env(safe-area-inset-right, 0px)) calc(4px + env(safe-area-inset-bottom, 0px))
        max(4px, env(safe-area-inset-left, 0px));
      border-width: 1px 0 0;
      border-radius: 0;
    }

    nav a {
      flex-direction: column;
      gap: 2px;
      min-height: 55px;
      padding: 4px 0;
      color: var(--text);
      font-size: 11px;
    }
  }

  @media (min-width: 1024.02px) {
    .shell:not(.solo) {
      grid-template-columns: clamp(200px, 18vw, 290px) minmax(0, 1fr);
    }

    header {
      grid-column: 1 / -1;
    }

    nav {
      position: sticky;
      top: var(--gap);
      flex-direction: column;
    }

    nav a {
      flex: none;
      justify-content: flex-start;
      gap: 12px;
    }
  }
</style>
