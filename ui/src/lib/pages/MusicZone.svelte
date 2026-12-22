<!-- One zone's strip: its spectrum, LEDs and segments, as the studio showed them. -->
<script lang="ts">
  import Analyzer from "../canvas/Analyzer.svelte";
  import { liveFeed } from "../canvas/feed";
  import Strip from "../canvas/Strip.svelte";
  import Track from "../canvas/Track.svelte";
  import type { ShowDocument, Zone } from "../api/types";
  import Card from "../components/Card.svelte";
  import ConfirmButton from "../components/ConfirmButton.svelte";
  import { segmentsOf, withSegments, type Layer } from "../logic/layers";
  import { settleLanes } from "../logic/lanes";
  import type { Segment } from "../logic/segment";
  import { addKind, autoSplit, newSegment, type Kind } from "../logic/segments";
  import SegmentList from "../panels/SegmentList.svelte";
  import type { Session } from "../stores/session";
  import { toast, undoToast } from "../stores/toasts";

  interface Props {
    session: Session;
    zone: Zone;
    surface: Zone["surfaces"][number];
    /** The palettes of the installed packs, by name. */
    palettes: ReadonlyMap<string, readonly string[]>;
  }

  let { session, zone, surface, palettes }: Props = $props();

  const NEW_PALETTES = ["Abyss", "Neon Pink", "Violet", "Synthwave", "Ocean", "Fire"];
  const KINDS: readonly Kind[] = ["Lows", "Mids", "Highs"];

  // The session and its stores never change; the page is remounted with them
  // svelte-ignore state_referenced_locally
  const show = session.show;
  // svelte-ignore state_referenced_locally
  const feed = liveFeed(session, surface.id);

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

  function writeLayers(change: (old: readonly Layer[]) => Layer[]): void {
    const id = sceneId;
    if (!id) return;
    show.edit(id, (doc) => {
      const target = doc.scenes.find((s) => s.id === id);
      if (target) target.layers_by_role[surface.role] = change(target.layers_by_role[surface.role] ?? []);
    });
  }

  const write = (next: readonly Segment[]): void => writeLayers((old) => withSegments(old, next, ledCount));
  const change = (next: Segment): void => write(segments.map((s) => (s.id === next.id ? next : s)));

  /** A change that can be taken back: the layers as they were. */
  function undoable(message: string, next: readonly Segment[]): void {
    const before = structuredClone($state.snapshot(layers)) as Layer[];
    write(next);
    undoToast(message, () => writeLayers(() => before));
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
    write(next);
    chosen = made.added.id;
    const where = `LEDs ${made.added.start}–${made.added.end}`;
    toast(`Added ${made.added.name} on ${where}${made.host ? `, the right half of ${made.host.name}` : ""}`);
  }

  function splitUp(): void {
    const colors = palettes.get("Deep Night") ?? colours().flat();
    const next = autoSplit(split, ledCount, colors, newId);
    undoable(`Split into ${next.length} segments`, next);
    chosen = next[0]?.id ?? null;
  }

  /** Reset runs on the controller, so it works without this page too. */
  async function reset(): Promise<void> {
    const doc = $show.doc;
    if (!doc) return;
    const before = structuredClone({ active: doc.active, scenes: doc.scenes, bindings: doc.bindings });
    try {
      await session.run((client) => client.post("/show/reset", { body: { zones: [zone.id] } }));
    } catch (cause) {
      toast(`Reset failed: ${(cause as Error).message}`);
      return;
    }
    chosen = undefined;
    undoToast("Reset to the default segments", () =>
      show.edit(zone.id, (now: ShowDocument) => Object.assign(now, structuredClone(before))),
    );
  }
</script>

{#if !scene}
  <Card title="Segments" key="segments">
    <p>{zone.name} plays no scene yet.</p>
    <button type="button" class="btn" onclick={() => void reset()}>Use the default segments</button>
  </Card>
{:else}
  <Card title="Spectrum" key="spectrum">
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
  <Card title="LEDs" key="strip">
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
  <Card title="Segments" key="segments">
    <div class="actions">
      <button type="button" class="btn" onclick={() => add()}>Add segment</button>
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
    <SegmentList {segments} {selected} {feed} onselect={(id) => (chosen = id)} onchange={change} />
  </Card>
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
