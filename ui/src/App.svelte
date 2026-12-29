<!-- The page the node serves: the header, the sections and the one that is open. -->
<script lang="ts">
  import { askingSaid } from "./lib/a11y/announce";
  import type { Scope } from "./lib/access/access";
  import Login from "./lib/access/Login.svelte";
  import Refused from "./lib/access/Refused.svelte";
  import { followScope } from "./lib/access/scope";
  import ScopeNote from "./lib/access/ScopeNote.svelte";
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
  import HostMenu from "./lib/hosts/HostMenu.svelte";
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
  import HeldOutput from "./lib/wizards/HeldOutput.svelte";
  import { BUILT } from "./lib/wizards/registry";
  import TaskLinks from "./lib/wizards/TaskLinks.svelte";
  import { fits, taskHref, taskOf, TASKS, type TaskId } from "./lib/wizards/tasks";

  const session = createSession({
    ...(typeof BroadcastChannel === "undefined" ? {} : { tabs: new BroadcastChannel("folo.session") }),
    onNotice: ({ reason }) =>
      toast(reason === "restarted" ? "Reloaded: the controller restarted" : "Reloaded: changed elsewhere"),
    onLimiterKept: () =>
      toast("The flash limiter is still on: the zones changed elsewhere. Switch it again if you want."),
  });
  const { app, live, saveState } = session;

  // What this browser's key may do; null until it is known
  const scope = followScope(session);
  const inside = $derived($app.loaded && !$app.signedOut);
  // The setup follows the scope the session began with: a later change must not
  // open it over what the page shows, such as a code that is shown only once.
  // Only a scope that couldn't be read at first is put right
  const scopeKnown = scope.known;
  let setupScope = $state<Scope | null>(null);
  let setupSettled = false;
  $effect(() => {
    if ($scope && setupSettled) return;
    setupScope = $scope;
    setupSettled = !!$scope && $scopeKnown;
  });
  const signOut = (): void =>
    void session.signOut().catch((cause: unknown) => toast(`Couldn't sign out: ${(cause as Error).message}`));

  const SECTIONS = { zones: Zones, sources: Sources, devices: Devices };
  let route = $state(routeOf(location.hash));
  let subroute = $state(subrouteOf(location.hash));
  let firstRun = $state<FirstRun>();
  // Until the first run has said otherwise: no section and no task is there
  // before the photosensitivity warning is answered, whatever the address says
  let settingUp = $state(true);
  let warned = $state(false);
  let leftWarning = $state(false);
  let hostsOpen = $state(false);
  // What the page shows waits for the key's scope, and so does the setup
  const ready = $derived(inside && !!$scope && !!setupScope);
  // Another key may owe the warning that the last one had answered
  $effect.pre(() => {
    if (!inside) {
      settingUp = true;
      warned = false;
    }
  });
  let task = $state(taskOf(location.hash));
  // Each task needs admin access
  const canSetUp = $derived(ready && $scope === "admin");
  const Task = $derived(canSetUp && warned && task && fits(task, $app.info?.role) ? BUILT[task] : undefined);

  /** The first run or a task wizard has the page to itself. */
  const alone = $derived((ready && settingUp) || !!Task);

  const here = $derived(
    $app.signedOut
      ? "Sign in"
      : Task && task
        ? TASKS[task].name
        : alone
          ? "Setup"
          : (ROUTES.find(([id]) => id === route)?.[1] ?? ""),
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
    return () => {
      scope.stop();
      session.stop();
    };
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
<div class={["shell", { solo: alone || $app.signedOut }]}>
  <header>
    <h1>FOLO</h1>
    <!-- Also while signed out: another controller may be the one that is wanted -->
    <button
      type="button"
      class="btn host"
      aria-expanded={hostsOpen}
      aria-controls={hostsOpen ? "controllers" : undefined}
      onclick={() => (hostsOpen = !hostsOpen)}
    >
      {$app.info?.name ?? "Controllers"} <span aria-hidden="true">▾</span>
    </button>
    <span class="pills">
      {#if inside && $live.state !== "online"}
        <Pill label="Offline" status="err" />
      {/if}
      {#if asking && canSetUp && !alone && route !== "sources"}
        <a class="link" href={routeHref("sources")}>
          <Pill label={askingSaid(asking)} status="warn" />
        </a>
      {/if}
      {#if $app.signedOut}
        <Pill label="Signed out" status="warn" />
      {:else if $saveState === "failed"}
        <Pill label="Save failed" status="err" />
        <button type="button" class="btn" onclick={() => void session.retry()}>Retry</button>
      {:else if $saveState === "unsaved"}
        <span class="unsaved"><Pill label="Unsaved" status="warn" /></span>
      {/if}
      {#if !alone && !$app.signedOut}
        <Switch label="Advanced" checked={$advanced} onchange={setAdvanced} />
      {/if}
    </span>
    <PageStatus connection={$live.state} save={$saveState} asking={alone || !canSetUp ? 0 : asking} />
  </header>

  <!-- A wizard has the page to itself. A row, a column or the bottom bar, by width -->
  <nav aria-label="Sections" hidden={alone || $app.signedOut}>
    {#each ROUTES as [id, name] (id)}
      <a href={routeHref(id)} aria-current={route === id ? "page" : undefined}>
        <NavIcon route={id} />
        <span>{name}</span>
      </a>
    {/each}
  </nav>

  {#snippet connected()}
    <p>You are connected to {$app.info?.name}. What this device may change is up to the key it uses.</p>
  {/snippet}

  <main>
    <HostMenu own={$app.info} bind:open={hostsOpen} />
    <Refused {session} />
    {#if inside && $app.info?.role === "controller" && $app.flashWarning}
      <HeldOutput warning={$app.flashWarning} {...leftWarning ? { onreview: () => firstRun?.review() } : {}} />
    {/if}
    {#if inside && setupScope}
      <!-- Without admin access there is nothing to set up here but the warning -->
      <FirstRun
        bind:this={firstRun}
        bind:open={settingUp}
        bind:warned
        bind:left={leftWarning}
        {session}
        paused={!!Task}
        {...setupScope === "control" ? { flow: "client" as const, pages: { connect: connected } } : {}}
      />
    {/if}

    <PageStart name={here} away={alone} />
    {#if inside && $scope === "control" && !alone && ["zones", "sources", "devices"].includes(route)}
      <ScopeNote onsignout={signOut} />
    {/if}
    {#if $app.signedOut}
      <Login {session} unsaved={$saveState === "failed"} />
    {:else if !ready || !$scope}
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
    {:else if route === "system"}
      {#if canSetUp}<TaskLinks section={route} role={$app.info?.role} />{/if}
      <System {session} advanced={$advanced} scope={$scope} />
    {:else}
      {const Section = $derived(SECTIONS[route])}
      {#if canSetUp}<TaskLinks section={route} role={$app.info?.role} />{/if}
      <Section {session} advanced={$advanced} scope={$scope} />
    {/if}

    <footer>
      <Switch label="Reduce transparency" bind:checked={reduce} onchange={setReduceTransparency} />
      <a class="link" href="./gallery.html">Component gallery</a>
      {#if ready && !alone}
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

  .host {
    min-width: 0;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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
    /* It comes with the first move of a drag: a new line in the header would shift the page under the finger */
    header {
      position: relative;
    }

    .unsaved {
      position: absolute;
      top: 100%;
      right: 0;
      z-index: 5;
      background: var(--glass-solid);
      border-radius: 999px;
      pointer-events: none;
    }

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
