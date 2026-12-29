<!-- One zone's strip: its spectrum, LEDs and segments, as the studio showed them. -->
<script lang="ts">
  import { tick } from "svelte";

  import Analyzer from "../canvas/Analyzer.svelte";
  import { liveFeed } from "../canvas/feed";
  import Strip from "../canvas/Strip.svelte";
  import Track from "../canvas/Track.svelte";
  import { holdFocus } from "../a11y/focus";
  import { duplicateKey, segmentAt, taken } from "../a11y/shortcuts";
  import type { ShowDocument, Zone } from "../api/types";
  import Card from "../components/Card.svelte";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import Sheet from "../components/Sheet.svelte";
  import ToolCard from "../components/ToolCard.svelte";
  import { phone } from "../layout";
  import { segmentsOf, withSegments, type Layer } from "../logic/layers";
  import { routeHref } from "../logic/routes";
  import { settleLanes } from "../logic/lanes";
  import type { Segment } from "../logic/segment";
  import { addKind, autoSplit, newSegment, uniqueName, type Kind } from "../logic/segments";
  import type { Reactive as Mode } from "../logic/ambient";
  import type { ParamsSchema } from "../logic/params";
  import Brightness from "../panels/Brightness.svelte";
  import { undoOf } from "../logic/macros";
  import Music from "../panels/Music.svelte";
  import Settings from "../panels/Settings.svelte";
  import ZoneBar from "../panels/ZoneBar.svelte";
  import type { Source } from "../stores/source";
  import { enforce } from "../logic/limits";
  import type { Reaction } from "../logic/reactions";
  import ColourRanges from "../panels/ColourRanges.svelte";
  import { entrySegments, type Entry, type Scene } from "../logic/library";
  import Inspector from "../panels/Inspector.svelte";
  import Knobs from "../panels/Knobs.svelte";
  import Library from "../panels/Library.svelte";
  import OtherLayers from "../panels/OtherLayers.svelte";
  import Reactive, { type Scope } from "../panels/Reactive.svelte";
  import SegmentList from "../panels/SegmentList.svelte";
  import type { Session } from "../stores/session";
  import { closeSheet, openSheets, sheet, showMenu, type SheetContent } from "../stores/sheets";
  import { toast, undoToast } from "../stores/toasts";

  interface Props {
    session: Session;
    zone: Zone;
    surface: Zone["surfaces"][number];
    /** The palettes of the installed packs, by name. */
    palettes: ReadonlyMap<string, readonly string[]>;
    reactions: readonly Reaction[];
    /** Which page of the zone: its controls, the scene gallery or the editor. */
    view: "home" | "gallery" | "edit";
  }

  let { session, zone, surface, palettes, reactions, view }: Props = $props();

  const NEW_PALETTES = ["Abyss", "Neon Pink", "Violet", "Synthwave", "Ocean", "Fire"];
  const KINDS: readonly Kind[] = ["Lows", "Mids", "Highs"];

  // The session and its stores never change; the page is remounted with them
  // svelte-ignore state_referenced_locally
  const show = session.show;
  // svelte-ignore state_referenced_locally
  const app = session.app;
  // svelte-ignore state_referenced_locally
  const sourceId = surface.sources[0] ?? "local";
  // svelte-ignore state_referenced_locally
  const feed = liveFeed(session, surface.id, sourceId);

  const ledCount = $derived(surface.cells_width ?? surface.resolution.width);
  const sceneId = $derived($show.doc?.active[zone.id]);
  const scene = $derived($show.doc?.scenes.find((s) => s.id === sceneId));
  const layers = $derived<readonly Layer[]>(scene?.layers_by_role[surface.role] ?? []);
  const segments = $derived(segmentsOf(layers, ledCount));

  let chosen = $state<string | null | undefined>(undefined);
  const selected = $derived(
    chosen === null || segments.some((s) => s.id === chosen) ? (chosen ?? null) : (segments[0]?.id ?? null),
  );
  let split = $state(6);
  /** The inspector's sheet, on phones. */
  let inspecting = $state(false);
  const current = $derived(segments.find((s) => s.id === selected));
  const schema = $derived(
    $app.effects.find((e) => e.id === "audio-visualizer")?.params_schema as ParamsSchema | undefined,
  );

  let list = $state<SegmentList>();
  let adder = $state<HTMLElement>();
  /** The panels follow the selection, so a button in them may go with it. */
  const refocus = (id: string | null = selected, rescue = holdFocus()): void =>
    void rescue(
      () => list?.row(id),
      () => adder,
    );

  const byId = (id: string | null): Segment | undefined => segments.find((s) => s.id === id);

  function duplicate(id = selected): void {
    const original = byId(id);
    if (!original) return;
    const copy = { ...original, id: newId(), name: uniqueName(segments, `${original.name} copy`), solo: false };
    const next = [...segments, copy].map((s) => ({ ...s }));
    // The copy takes a row of its own
    settleLanes(next, copy.id);
    write(next);
    chosen = copy.id;
    refocus();
  }

  function remove(id: string | null = selected): void {
    const index = segments.findIndex((s) => s.id === id);
    const gone = segments[index];
    if (!gone) return;
    const next = segments.filter((s) => s !== gone);
    const neighbour = next[Math.min(index, next.length - 1)]?.id ?? null;
    if (id === selected) chosen = neighbour;
    inspecting = false;
    undoable(`Deleted ${gone.name}`, next);
    refocus(neighbour);
  }

  function react(reaction: Reaction, scope: Scope, keepRange: boolean): void {
    if (scope === "new" || (scope === "selected" && !current)) {
      const name = uniqueName(segments, reaction.name);
      const before = structuredClone($state.snapshot(layers)) as Layer[];
      const id = sceneId;
      const role = surface.role;
      add({ name, ...reaction.range, ...reaction.response });
      undoToast(`Added ${name}`, () => writeLayers(() => before, id, role));
      return;
    }
    if (scope === "all") {
      if (!segments.length) {
        toast("There are no segments yet");
        return;
      }
      const next = segments.map((s) => ({ ...s, ...reaction.response }));
      undoable(`${reaction.name} applied to all ${next.length} segments`, next);
      return;
    }
    if (!current) return;
    const next = { ...current, ...reaction.response, ...(keepRange ? {} : reaction.range) };
    enforce(next, null, ledCount);
    undoable(
      `${reaction.name} applied to ${current.name}`,
      segments.map((s) => (s.id === next.id ? next : s)),
    );
  }

  function writeZone(change: (now: Zone) => void): void {
    session.zones.edit(zone.id, (doc) => {
      const target = doc.zones.find((z) => z.id === zone.id);
      if (target) change(target);
    });
  }

  const setReactive = (reactive: Mode): void => writeZone((z) => (z.reactive = reactive));

  // Brightness is the zone's: every surface of it
  const setBrightness = (master: number): void => writeZone((z) => z.surfaces.forEach((s) => (s.master = master)));

  async function toggleOutput(): Promise<void> {
    const path = zone.active ? "/zones/{id}/deactivate" : "/zones/{id}/activate";
    try {
      await session.run((client) => client.post(path, { path: { id: zone.id } }));
    } catch (cause) {
      toast(`Couldn't switch the lights: ${(cause as Error).message}`);
    }
  }

  // svelte-ignore state_referenced_locally
  const sources = session.sources;
  // The source by id, for while the document doesn't list it (the local one)
  let defaults = $state.raw<Source | undefined>(undefined);
  $effect(() => {
    void session.client
      .get("/sources/{id}", { path: { id: sourceId } })
      .then((source) => (defaults = source))
      .catch(() => undefined);
  });
  const played = $derived($sources.doc?.sources.find((s) => s.id === sourceId) ?? defaults);

  let settingsCard = $state<ReturnType<typeof Card>>();

  async function showWarning(): Promise<void> {
    settingsCard?.open();
    await tick();
    document.getElementById("photosensitivity-warning")?.focus();
  }

  let musicCard = $state<HTMLElement>();

  const flip = (id: string, key: "solo" | "enabled"): void => {
    const segment = byId(id);
    if (segment) change({ ...segment, [key]: !segment[key] });
  };

  let opened = $state.raw<{ id: string; menu: SheetContent } | null>(null);
  // Its segment may go while the menu is open: deleted elsewhere, or by an Undo
  $effect(() => {
    if (opened && $sheet === opened.menu && !byId(opened.id)) closeSheet();
  });

  /** A segment's menu: quicker ways to what its row and the inspector offer. It keeps to that segment. */
  function menu({ id, name, solo, enabled }: Segment): void {
    chosen = id;
    const actions = [
      ...(phone.current ? [{ label: "Edit", run: () => (inspecting = true) }] : []),
      { label: solo ? "Stop solo" : "Solo", run: () => flip(id, "solo") },
      { label: enabled ? "Turn off" : "Turn on", run: () => flip(id, "enabled") },
      { label: "Duplicate", run: () => duplicate(id) },
      { label: "Delete", run: () => remove(id), danger: true },
    ];
    opened = { id, menu: showMenu(name, actions) };
  }

  /** Escape, Delete on a segment, and Ctrl/⌘+D, except while typing. */
  function shortcut(event: KeyboardEvent): void {
    // An open sheet has the keys to itself, and Escape closes it
    if ($openSheets) return;
    if (view !== "edit" || taken(event)) return;
    if (event.key === "Delete") {
      const id = segmentAt(event.target, selected);
      if (!id) return;
      // Held down, it would go through the list
      if (!event.repeat) remove(id);
    } else if (!current) return;
    else if (event.key === "Escape") {
      const { id } = current;
      chosen = null;
      refocus(id);
    } else if (duplicateKey(event)) duplicate();
    else return;
    event.preventDefault();
  }

  const startDrag = (): (() => void) => session.drag();

  const newId = (): string =>
    Array.from(crypto.getRandomValues(new Uint8Array(4)), (b) => b.toString(16).padStart(2, "0")).join("");

  function colours(): readonly (readonly string[])[] {
    const named = NEW_PALETTES.flatMap((name) => {
      const palette = palettes.get(name);
      return palette ? [palette] : [];
    });
    return named.length ? named : [["#4B00FF", "#8F00FF"]];
  }

  function writeLayers(change: (old: readonly Layer[]) => Layer[], id = sceneId, role = surface.role): void {
    if (!id) return;
    show.edit(id, (doc) => {
      const target = doc.scenes.find((s) => s.id === id);
      if (target) target.layers_by_role[role] = change(target.layers_by_role[role] ?? []);
    });
  }

  /** The scene with its knobs and what they set, on every surface it plays on. */
  function writeScene(next: Scene, said?: string): void {
    const id = next.id;
    const back = undoOf(structuredClone($state.snapshot(scene)) as Scene, next);
    const put = (make: (now: Scene) => Scene): void =>
      show.edit(id, (doc) => {
        const target = doc.scenes.find((s) => s.id === id);
        if (!target) return;
        const { macros, layers_by_role } = make(target);
        Object.assign(target, { macros, layers_by_role });
      });
    put(() => next);
    if (said) undoToast(said, () => put(back));
  }

  const write = (next: readonly Segment[]): void => writeLayers((old) => withSegments(old, next, ledCount));
  const change = (next: Segment): void => write(segments.map((s) => (s.id === next.id ? next : s)));

  /** A change that can be taken back: the layers as they were. */
  function undoable(message: string, next: readonly Segment[]): void {
    const before = structuredClone($state.snapshot(layers)) as Layer[];
    // Another scene may be playing by the time it is taken back
    const id = sceneId;
    const role = surface.role;
    write(next);
    undoToast(message, () => writeLayers(() => before, id, role));
  }

  function add(partial: Partial<Segment> = {}, others: readonly Segment[] = segments): void {
    const id = newId();
    // Copies, so that pinning every row changes no one else's
    const next = [...others, newSegment(others, ledCount, { ...partial, id }, colours())].map((s) => ({ ...s }));
    settleLanes(next, id);
    write(next);
    chosen = id;
  }

  function addOfKind(kind: Kind): void {
    const made = addKind(segments, kind, ledCount, selected, newId());
    if (!made) {
      toast("No room on the strip for another segment");
      return;
    }
    const next = made.segments.map((s) => ({ ...s }));
    settleLanes(next, made.added.id);
    const before = structuredClone($state.snapshot(layers)) as Layer[];
    const id = sceneId;
    const role = surface.role;
    write(next);
    chosen = made.added.id;
    const where = `LEDs ${made.added.start}–${made.added.end}`;
    const taken = made.host ? `, the right half of ${made.host.name}` : "";
    undoToast(`Added ${made.added.name} on ${where}${taken}`, () => writeLayers(() => before, id, role));
  }

  function splitUp(): void {
    const colors = palettes.get("Deep Night") ?? colours().flat();
    const next = autoSplit(split, ledCount, colors, newId);
    undoable(`Split into ${next.length} segments`, next);
    chosen = next[0]?.id ?? null;
  }

  /**
   * Puts back the scene this zone plays now, and its brightness and background,
   * after the controller changed them. Other zones' changes stay.
   */
  function snapshot(): (replaced?: ShowDocument["scenes"]) => void {
    const before = scene && structuredClone(scene);
    const looks = zone.surfaces.map((s) => ({ id: s.id, master: s.master, background: s.background }));
    const zoneId = zone.id;
    return (replaced = []) => {
      show.edit(zoneId, (doc: ShowDocument) => {
        for (const old of replaced) {
          const i = doc.scenes.findIndex((s) => s.id === old.id);
          if (i < 0) doc.scenes.push(structuredClone(old));
          else doc.scenes[i] = structuredClone(old);
        }
        if (!before) {
          doc.active = Object.fromEntries(Object.entries(doc.active).filter(([id]) => id !== zoneId));
          return;
        }
        const at = doc.scenes.findIndex((s) => s.id === before.id);
        if (at < 0) doc.scenes.push(structuredClone(before));
        else doc.scenes[at] = structuredClone(before);
        doc.active[zoneId] = before.id;
      });
      session.zones.edit(zoneId, (doc) => {
        for (const surface of doc.zones.find((z) => z.id === zoneId)?.surfaces ?? []) {
          const look = looks.find((l) => l.id === surface.id);
          if (look) Object.assign(surface, { master: look.master, background: look.background });
        }
      });
    };
  }

  /** Applying runs on the controller, which copies the scene into the show. */
  async function apply(entry: Entry): Promise<void> {
    if (!$show.doc) return;
    const before = structuredClone($show.doc.scenes);
    const undo = snapshot();
    try {
      await session.run((client) =>
        client.post("/scenes/{ref}/apply", { path: { ref: entry.ref }, body: { zone: zone.id } }),
      );
    } catch (cause) {
      toast(`Couldn't apply ${entry.name}: ${(cause as Error).message}`);
      return;
    }
    // It may have replaced the zone's earlier copy of the scene, changes and all
    const now = new Map($show.doc.scenes.map((s) => [s.id, JSON.stringify(s)]));
    const replaced = before.filter((s) => JSON.stringify(s) !== now.get(s.id));
    chosen = entrySegments(entry, ledCount)[0]?.id;
    undoToast(`${entry.name} is on`, () => {
      undo(replaced);
    });
  }

  /** Reset runs on the controller, so it works without this page too. */
  async function reset(): Promise<void> {
    if (!$show.doc) return;
    const undo = snapshot();
    const rescue = holdFocus();
    try {
      await session.run((client) => client.post("/show/reset", { body: { zones: [zone.id] } }));
    } catch (cause) {
      toast(`Reset failed: ${(cause as Error).message}`);
      return;
    }
    chosen = undefined;
    refocus(selected, rescue);
    undoToast("Reset to the default segments", undo);
  }
</script>

<svelte:window onkeydown={shortcut} />

{#snippet settings()}
  <Card bind:this={settingsCard} title="Settings" key="settings" folded>
    <Settings {session} {zone} {surface} />
  </Card>
{/snippet}

{#snippet knobs(of: Scene, editing: boolean)}
  <Knobs scene={of} effects={$app.effects} {layers} {editing} {startDrag} {newId} onchange={writeScene} />
{/snippet}

<!-- On phones the list and the sliders come first, and these are folded until asked for -->
{#snippet canvases()}
  <Card title="Spectrum" key="spectrum" folded={phone.current}>
    <Analyzer
      {segments}
      {selected}
      {feed}
      {startDrag}
      onselect={(id) => (chosen = id)}
      onchange={change}
      oncreate={(box) => add(box)}
    />
  </Card>
  <Card title="LEDs" key="strip" folded={phone.current}>
    <Brightness master={surface.master} {startDrag} onchange={setBrightness} />
    <Strip {segments} {selected} {ledCount} {feed} onselect={(id) => (chosen = id)} />
    <Track
      {segments}
      {selected}
      {ledCount}
      {feed}
      {startDrag}
      onselect={(id) => (chosen = id)}
      onchange={change}
      oncommit={write}
      oncreate={(place, others) => add(place, others)}
    />
  </Card>
{/snippet}

{#snippet inspector()}
  {#if current}
    {#key current.id}
      <Inspector
        segment={current}
        {ledCount}
        {schema}
        {palettes}
        {feed}
        {startDrag}
        onchange={change}
        onduplicate={() => duplicate()}
        ondelete={() => remove()}
      />
    {/key}
  {:else}
    <p>Pick a segment from the list, or draw one on the LED track or the spectrum.</p>
  {/if}
{/snippet}

{#if view === "home"}
  <div class="panes home">
    <ZoneBar
      {session}
      {zone}
      master={surface.master}
      {sourceId}
      {startDrag}
      onbrightness={setBrightness}
      onreactive={setReactive}
      onoutput={() => void toggleOutput()}
      onambient={() => (location.hash = `${routeHref("zones")}/${zone.id}`)}
      onmusic={() => musicCard?.scrollIntoView({ block: "start" })}
    />
    {#if played}
      <div class="music" bind:this={musicCard}>
        <Card title="Music" key="music">
          <Music {session} {zone} source={played} {startDrag} onzone={writeZone} />
        </Card>
      </div>
    {/if}
    {@render settings()}
  </div>
{:else if view === "gallery"}
  {#if scene}
    <Card title="Knobs" key="macros">{@render knobs(scene, false)}</Card>
  {/if}
  <Card title="Effects" key="effects">
    <Library
      {session}
      {segments}
      {layers}
      macros={scene?.macros ?? []}
      {ledCount}
      {reactions}
      {newId}
      onapply={(entry) => void apply(entry)}
      onwarning={() => void showWarning()}
    />
  </Card>
  {@render settings()}
{:else if !scene}
  <Card title="Segments" key="segments">
    <p>{zone.name} plays no scene yet.</p>
    <button type="button" class="btn" onclick={() => void reset()}>Use the default segments</button>
  </Card>
  {@render settings()}
{:else}
  <div class="panes editor">
    {#if !phone.current}
      <div class="pane wide">{@render canvases()}</div>
    {/if}
    <div class="pane">
      <Card title="Segments" key="segments">
        <div class="actions">
          <button type="button" class="btn" bind:this={adder} onclick={() => add()}>Add segment</button>
          {#each KINDS as kind (kind)}
            <button type="button" class="btn" onclick={() => addOfKind(kind)}>+ {kind}</button>
          {/each}
          <span class="split">
            <input
              type="number"
              min="1"
              max={Math.min(16, ledCount)}
              aria-label="Segments to split into"
              bind:value={split}
            />
            <ConfirmButton label="Auto split" confirm="Replace all?" needed={segments.length > 0} onconfirm={splitUp} />
          </span>
          <ConfirmButton label="Clear" confirm="Confirm clear" onconfirm={() => undoable("Segments cleared", [])} />
          <ConfirmButton
            label="Reset all"
            confirm="Confirm reset"
            title="Back to the default scene, brightness 100% and a black background"
            onconfirm={() => void reset()}
          />
        </div>
        <SegmentList
          bind:this={list}
          {segments}
          {selected}
          {feed}
          opens={phone.current}
          onselect={(id) => {
            chosen = id;
            inspecting = phone.current;
          }}
          onmenu={menu}
          onchange={change}
        />
      </Card>
      <ToolCard title="Colours by range" key="colors">
        <ColourRanges {segments} {palettes} onchange={write} />
      </ToolCard>
      <ToolCard title="Reactive presets" key="reactive">
        <Reactive segment={current} {reactions} onapply={react} />
      </ToolCard>
      <ToolCard title="Knobs" key="macros">{@render knobs(scene, true)}</ToolCard>
      <ToolCard title="More layers" key="layers">
        <OtherLayers
          {layers}
          effects={$app.effects}
          {palettes}
          {startDrag}
          {newId}
          onchange={(next) => writeLayers((old) => old.map((l) => (l.id === next.id ? next : l)))}
          onstack={(said, next) => {
            const before = structuredClone($state.snapshot(layers)) as Layer[];
            const id = sceneId;
            const role = surface.role;
            writeLayers(() => next);
            undoToast(said, () => writeLayers(() => before, id, role));
          }}
        />
      </ToolCard>
      {#if phone.current}
        {@render canvases()}
      {/if}
      {@render settings()}
    </div>
    {#if phone.current}
      <Sheet title="Selected segment" bind:open={inspecting} children={inspector} />
    {:else}
      <div class="inspector">
        <Card title="Selected segment" key="inspector" children={inspector} />
      </div>
    {/if}
  </div>
{/if}

<style>
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }

  .split {
    display: inline-flex;
    gap: 4px;
  }

  /* What spans two rows takes its extra height from the second */
  .panes {
    grid-template-rows: auto 1fr;
  }

  @media (min-width: 600px) {
    .music {
      grid-row: span 2;
    }
  }

  @media (min-width: 1024.02px) {
    .editor > .wide {
      grid-column: auto;
    }

    /* Beside both, in view, and scrolled by itself */
    .inspector {
      position: sticky;
      top: var(--gap);
      grid-area: 1 / 2 / span 2;
      max-height: calc(100vh - 2 * var(--gap));
      overflow-y: auto;
      border-radius: var(--radius);
    }
  }

  input {
    width: 56px;
    padding: 4px 8px;
    background: var(--well);
    border: 1px solid var(--line-2);
    border-radius: var(--radius-control);
    color: var(--text);
    font: inherit;
  }
</style>
