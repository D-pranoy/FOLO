<!-- The lane track: move and resize segments, or draw a new one on a row. -->
<script lang="ts">
  import { createLayer, createDrawing, fitCanvas } from "../render/canvas";
  import type { Segment } from "../logic/segment";
  import type { Feed } from "./feed";
  import { capture, createHold, localPos, noDrag, type StartDrag } from "./pointer";
  import {
    computeLanes,
    dragTrack,
    drawLevelBars,
    drawTrackLayer,
    hitTrack,
    laneAt,
    ledGeometry,
    rowOf,
    settle,
    trackHeight,
    trackKey,
    type Dragged,
    type Lanes,
    type TrackDrag,
    type TrackModel,
  } from "./track";

  interface Props {
    segments: readonly Segment[];
    selected: string | null;
    ledCount: number;
    feed: Feed;
    onselect: (id: string | null) => void;
    /** A segment as a drag has it now. */
    onchange: (segment: Segment) => void;
    /** The end of a drag: every segment with its row. */
    oncommit: (segments: Segment[]) => void;
    /** A new segment drawn on a row, and the others with their rows. */
    oncreate: (place: { start: number; end: number; lane: number }, others: Segment[]) => void;
    startDrag?: StartDrag;
  }

  let {
    segments,
    selected,
    ledCount,
    feed,
    onselect,
    onchange,
    oncommit,
    oncreate,
    startDrag = noDrag,
  }: Props = $props();

  const layer = createLayer();
  let readout = $state({ text: "", flip: false });
  let drag: (TrackDrag & { now: Dragged | null }) | null = null;
  let dragLanes = $state.raw<Lanes | null>(null);
  let creating = $state.raw<{ a: number; b: number; row: number; lanes: Lanes } | null>(null);
  const hold = createHold();
  // Leaving the page mid-drag ends it too
  $effect(() => hold.drop);
  let element: HTMLCanvasElement;

  const lanes = $derived(dragLanes ?? creating?.lanes ?? computeLanes(segments));
  const height = $derived(trackHeight(lanes.count));
  const leds = () => ledGeometry(element.clientWidth, ledCount);

  function draw(): void {
    const surface = fitCanvas(element);
    const { ctx, width } = surface;
    const g = ledGeometry(width, ledCount);
    const model: TrackModel = {
      segments,
      selected,
      lanes,
      dragging: Boolean(dragLanes || creating),
      creating,
    };
    ctx.clearRect(0, 0, width, surface.height);
    ctx.drawImage(
      layer(element, trackKey(g, model), (c, w, h) => drawTrackLayer(c, w, h, g, model)),
      0,
      0,
      width,
      surface.height,
    );
    drawLevelBars(ctx, g, model, feed.levels());
  }

  function down(event: PointerEvent): void {
    if (event.button !== 0 || !hold.take(event.pointerId, startDrag)) return;
    const { x, y } = localPos(event);
    const g = leds();
    const now = computeLanes(segments);
    const hit = hitTrack(g, now, segments, selected, x, y, event.pointerType === "touch");
    capture(event);
    if (hit) {
      onselect(hit.segment.id);
      drag = { part: hit.part, original: { ...hit.segment }, base: now, x, now: null };
      dragLanes = now;
    } else {
      const led = g.index(x);
      creating = { a: led, b: led, row: laneAt(y, now.count), lanes: now };
    }
  }

  function move(event: PointerEvent): void {
    if (hold.busy && !hold.owns(event.pointerId)) return;
    const { x, y } = localPos(event);
    const g = leds();
    const flip = x > element.clientWidth * 0.55;
    if (drag) {
      const next = dragTrack(g, drag, x, y);
      drag.now = next;
      dragLanes = next.lanes;
      if (drag.part === "move") element.style.cursor = "grabbing";
      const s = next.segment;
      readout = { text: `${s.name} · LED ${s.start}–${s.end} (${s.end - s.start + 1}) · row ${next.row + 1}`, flip };
      onchange(s);
    } else if (creating) {
      creating = { ...creating, b: g.index(x) };
      readout = { text: `LED ${Math.min(creating.a, creating.b)}–${Math.max(creating.a, creating.b)}`, flip };
    } else {
      const hit = hitTrack(g, lanes, segments, selected, x, y, event.pointerType === "touch");
      element.style.cursor = hit ? (hit.part === "move" ? "grab" : "ew-resize") : "crosshair";
      readout = { text: hit ? `LED ${g.index(x)} · ${hit.segment.name}` : `LED ${g.index(x)}`, flip };
    }
  }

  function end(event: PointerEvent): void {
    if (!hold.owns(event.pointerId)) return;
    element.style.cursor = "crosshair";
    if (drag) {
      const { base, original, now } = drag;
      drag = null;
      dragLanes = null;
      if (now) oncommit(settle(segments, base, now.segment, now.row ?? rowOf(base, original.id)));
    } else if (creating) {
      const { a, b, row, lanes: base } = creating;
      creating = null;
      // A press that didn't move deselects
      if (Math.abs(b - a) < 1) onselect(null);
      else oncreate({ start: Math.min(a, b), end: Math.max(a, b), lane: row }, settle(segments, base, null));
    }
    hold.drop();
  }
  const canvas = createDrawing(draw, () => feed.watch);
  $effect(() => {
    // What the drawing reads
    void [segments, selected, ledCount, lanes, creating, height, feed];
    canvas.invalidate();
  });
</script>

<div class="wrap">
  <canvas
    bind:this={element}
    style:height={`${height}px`}
    aria-label="Segment track"
    {@attach canvas.attach}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={end}
    onpointercancel={end}
    onlostpointercapture={end}
    onpointerleave={() => (readout = { text: "", flip: false })}
  ></canvas>
  {#if readout.text}<span class={["readout", { flip: readout.flip }]}>{readout.text}</span>{/if}
</div>

<style>
  .wrap {
    position: relative;
  }

  canvas {
    display: block;
    width: 100%;
    cursor: crosshair;
    touch-action: none;
  }

  .readout {
    position: absolute;
    bottom: 4px;
    right: 14px;
    padding: 2px 8px;
    background: var(--glass-solid);
    border-radius: var(--radius-control);
    font: 12px var(--mono);
    pointer-events: none;
  }

  .flip {
    right: auto;
    left: 16px;
  }
</style>
