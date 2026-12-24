<!-- The page the node serves: the header, the sections and the one that is open. -->
<script lang="ts">
  import type { Scope } from "./lib/access/access";
  import Login from "./lib/access/Login.svelte";
  import Refused from "./lib/access/Refused.svelte";
  import { followScope } from "./lib/access/scope";
  import ScopeNote from "./lib/access/ScopeNote.svelte";
  import { reduceTransparency, setReduceTransparency } from "./lib/appearance";
  import Panel from "./lib/components/Panel.svelte";
  import Pill from "./lib/components/Pill.svelte";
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
  import { createSession } from "./lib/stores/session";
  import { toast } from "./lib/stores/toasts";
  import FirstRun from "./lib/wizards/FirstRun.svelte";

  const session = createSession({
    ...(typeof BroadcastChannel === "undefined" ? {} : { tabs: new BroadcastChannel("folo.session") }),
    onNotice: ({ reason }) =>
      toast(reason === "restarted" ? "Reloaded: the controller restarted" : "Reloaded: changed elsewhere"),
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
  let settingUp = $state(false);
  let hostsOpen = $state(false);
  // The zone Home and Scenes show, kept while another section is open
  let picked = $state("");

  let reduce = $state(reduceTransparency());
  let palettes = $state.raw<ReadonlyMap<string, readonly string[]>>(new Map());

  $effect(() => {
    session.start();
    return () => {
      scope.stop();
      session.stop();
    };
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
  }}
/>

<main>
  <header>
    <h1>FOLO</h1>
    <!-- Also while signed out: another controller may be the one that is wanted -->
    <button type="button" class="btn" aria-expanded={hostsOpen} onclick={() => (hostsOpen = !hostsOpen)}>
      {$app.info?.name ?? "Controllers"} <span aria-hidden="true">▾</span>
    </button>
    <span class="pills">
      {#if inside && $live.state !== "online"}
        <Pill label="Offline" status="err" />
      {/if}
      {#if $app.signedOut}
        <Pill label="Signed out" status="warn" />
      {:else if $saveState === "failed"}
        <Pill label="Save failed" status="err" />
        <button type="button" class="btn" onclick={() => void session.retry()}>Retry</button>
      {:else if $saveState === "unsaved"}
        <Pill label="Unsaved" status="warn" />
      {/if}
    </span>
  </header>
  <HostMenu own={$app.info} bind:open={hostsOpen} />
  <Refused {session} />

  {#if inside && setupScope}
    <!-- Without admin access there is nothing to set up here but the warning -->
    <FirstRun
      bind:this={firstRun}
      bind:open={settingUp}
      {session}
      {...setupScope === "control" ? { flow: "client" as const, pages: { connect: connected } } : {}}
    />
  {/if}
  {#snippet connected()}
    <p>You are connected to {$app.info?.name}. What this device may change is up to the key it uses.</p>
  {/snippet}

  <!-- The first run has the page to itself -->
  <nav aria-label="Sections" hidden={settingUp || $app.signedOut}>
    {#each ROUTES as [id, name] (id)}
      <a class="btn" href={routeHref(id)} aria-current={route === id ? "page" : undefined}>{name}</a>
    {/each}
    <span class="advanced"><Switch label="Advanced" checked={$advanced} onchange={setAdvanced} /></span>
  </nav>

  {#if inside && $scope === "control" && !settingUp && ["zones", "sources", "devices"].includes(route)}
    <ScopeNote onsignout={signOut} />
  {/if}

  {#if $app.signedOut}
    <Login {session} unsaved={$saveState === "failed"} />
  {:else if !$app.loaded || !$scope || !setupScope}
    <Panel>
      <p>{$app.error ? `Can't reach FOLO (${$app.error.message}). Trying again…` : "Connecting…"}</p>
    </Panel>
  {:else if settingUp}
    <!-- Nothing else until it is done or skipped -->
  {:else if route === "home"}
    <Home {session} {palettes} {reactions} bind:picked />
  {:else if route === "scenes"}
    <Scenes {session} {palettes} {reactions} editing={subroute === "edit"} bind:picked />
  {:else if route === "system"}
    <System {session} advanced={$advanced} scope={$scope} />
  {:else}
    {const Section = $derived(SECTIONS[route])}
    <Section {session} advanced={$advanced} />
  {/if}

  <footer>
    <Switch label="Reduce transparency" bind:checked={reduce} onchange={setReduceTransparency} />
    <a href="./gallery.html">Component gallery</a>
    {#if inside && !settingUp}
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
