<!-- The page the node serves. More sections arrive with RB-11's later steps. -->
<script lang="ts">
  import { reduceTransparency, setReduceTransparency } from "./lib/appearance";
  import Panel from "./lib/components/Panel.svelte";
  import Pill from "./lib/components/Pill.svelte";
  import Segmented from "./lib/components/Segmented.svelte";
  import Switch from "./lib/components/Switch.svelte";
  import Toasts from "./lib/components/Toasts.svelte";
  import { uniqueName } from "./lib/logic/segments";
  import { toReaction, type Reaction } from "./lib/logic/reactions";
  import MusicZone from "./lib/pages/MusicZone.svelte";
  import { createSession } from "./lib/stores/session";
  import { toast } from "./lib/stores/toasts";

  const session = createSession({
    onNotice: ({ reason }) =>
      toast(reason === "restarted" ? "Reloaded: the controller restarted" : "Reloaded: changed elsewhere"),
  });
  const { zones, app, live, saveState } = session;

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

  // Zones with a strip; the music zone first
  const playable = $derived(
    ($zones.doc?.zones ?? [])
      .filter((z) => z.surfaces.some((s) => s.kind === "strip"))
      .sort((a, b) => Number(b.type === "music") - Number(a.type === "music")),
  );
  // Two zones may have one name, so each is picked by its id
  const names = $derived(
    playable.reduce<{ name: string; id: string }[]>(
      (made, z) => [...made, { id: z.id, name: uniqueName(made, z.name) }],
      [],
    ),
  );
  let picked = $state("");
  const zone = $derived(playable.find((z) => z.id === picked) ?? playable[0]);
  const surface = $derived(zone?.surfaces.find((s) => s.kind === "strip"));
</script>

<main>
  <header>
    <h1>FOLO</h1>
    {#if playable.length > 1}
      <Segmented
        label="Zone"
        options={names.map((n) => n.name)}
        bind:value={
          () => names.find((n) => n.id === zone?.id)?.name ?? "",
          (v) => (picked = names.find((n) => n.name === v)?.id ?? "")
        }
      />
    {/if}
    <span class="pills">
      {#if $app.loaded && $live.state !== "online"}
        <Pill label="Offline" status="err" />
      {/if}
      {#if $saveState === "failed"}
        <Pill label="Save failed" status="err" />
        <button type="button" class="btn" onclick={() => void session.retry()}>Retry</button>
      {:else if $saveState === "unsaved"}
        <Pill label="Unsaved" status="warn" />
      {/if}
    </span>
  </header>

  {#if !$app.loaded}
    <Panel>
      <p>{$app.error ? `Can't reach FOLO (${$app.error.message}). Trying again…` : "Connecting…"}</p>
    </Panel>
  {:else if zone && surface}
    {#key `${zone.id}/${surface.id}/${surface.sources[0] ?? ""}`}
      <MusicZone {session} {zone} {surface} {palettes} {reactions} />
    {/key}
  {:else}
    <Panel title="No zone yet">
      <p>There is no zone with a light strip to show. Zone setup is still being built in this interface.</p>
    </Panel>
  {/if}

  <footer>
    <Switch label="Reduce transparency" bind:checked={reduce} onchange={setReduceTransparency} />
    <a href="./gallery.html">Component gallery</a>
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
  footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 14px;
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
