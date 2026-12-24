<!-- The lane track: move and resize segments, or draw a new one on a row. -->
<script lang="ts">
  import { coarse } from "../layout";
  import { createLayer, createDrawing, fitCanvas } from "../render/canvas";
  import { createPress } from "../gestures/longpress";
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
    WHOLE,
  } from "./track";
  import { scrollsPage } from "./touch";
  import { createPinch, fitSpan, maxSpanZoom, spanAt, wheelFactor, wheelPan } from "./zoom";
  import ZoomBar from "./ZoomBar.svelte";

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
  const pinch = createPinch();
  /** A finger on an empty part: it scrolls the page, and draws once held. */
  const press = createPress();
  $effect(() => press.cancel);
  /** What was selected when the first finger landed. */
  let kept: string | null = null;
  let zoomed = $state.raw(WHOLE);
  const span = $derived(fitSpan(zoomed, ledCount));

  const lanes = $derived(dragLanes ?? creating?.lanes ?? computeLanes(segments));
  const height = $derived(trackHeight(lanes.count));
  const leds = () => ledGeometry(element.clientWidth, ledCount, span);

  /** Zooms, keeping the place `led` at `x`. */
  function zoomTo(zoom: number, led: number, x: number): void {
    zoomed = spanAt(element.clientWidth, ledCount, zoom, led, x);
  }

  function zoomBy(factor: number): void {
    const middle = element.clientWidth / 2;
    const s = segments.find((s) => s.id === selected);
    zoomTo(span.zoom * factor, s ? (s.start + s.end + 1) / 2 : leds().at(middle), middle);
  }

  function wheel(event: WheelEvent): void {
    const { x } = localPos(event);
    if (hold.busy) return;
    if (event.ctrlKey) zoomTo(span.zoom * wheelFactor(event.deltaY), leds().at(x), x);
    else if (span.zoom > 1 && wheelPan(event)) zoomTo(span.zoom, leds().at(x), x - wheelPan(event));
    else return;
    event.preventDefault();
  }

  /** Two fingers zoom instead: what the first had begun is taken back. */
  function abandon(): void {
    press.cancel();
    if (drag?.now) onchange(drag.original);
    drag = null;
    dragLanes = creating = null;
    readout = { text: "", flip: false };
    if (selected !== kept) onselect(kept);
    hold.drop();
  }

  function draw(): void {
    const surface = fitCanvas(element);
    const { ctx, width } = surface;
    const g = ledGeometry(width, ledCount, span);
    const model: TrackModel = {
      segments,
      selected,
      lanes,
      dragging: Boolean(dragLanes || creating),
      creating,
      touch: coarse.current,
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
    if (event.button !== 0) return;
    const { x, y } = localPos(event);
    if (event.pointerType === "touch" && pinch.down(event.pointerId, { x, y })) return abandon();
    kept = selected;
    if (hold.busy) return;
    const g = leds();
    const now = computeLanes(segments);
    const hit = hitTrack(g, now, segments, selected, x, y, event.pointerType === "touch");
    const create = (): void => {
      if (!hold.take(event.pointerId, startDrag)) return;
      const led = g.index(x);
      creating = { a: led, b: led, row: laneAt(y, now.count), lanes: now };
      readout = { text: `LED ${led}`, flip: x > element.clientWidth * 0.55 };
    };
    if (!hit && event.pointerType === "touch") {
      press.down(event.pointerId, event.clientX, event.clientY, create);
      return;
    }
    capture(event);
    if (hit) {
      if (!hold.take(event.pointerId, startDrag)) return;
      onselect(hit.segment.id);
      drag = { part: hit.part, original: { ...hit.segment }, base: now, x, now: null };
      dragLanes = now;
    } else create();
  }

  function move(event: PointerEvent): void {
    const { x, y } = localPos(event);
    const g = leds();
    press.move(event.pointerId, event.clientX, event.clientY);
    const two = pinch.move(event.pointerId, { x, y });
    if (two) return zoomTo(span.zoom * two.factor, g.at(two.from.x), two.to.x);
    if (pinch.pinching || (hold.busy && !hold.owns(event.pointerId))) return;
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
    pinch.up(event.pointerId);
    if (press.waiting(event.pointerId)) {
      press.cancel();
      if (event.type === "pointerup") onselect(null);
    }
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
      if (event.type === "pointercancel") readout = { text: "", flip: false };
      else if (Math.abs(b - a) < 1) onselect(null);
      else oncreate({ start: Math.min(a, b), end: Math.max(a, b), lane: row }, settle(segments, base, null));
    }
    hold.drop();
  }
  const canvas = createDrawing(draw, () => feed.watch);
  $effect(() => {
    // What the drawing reads
    void [segments, selected, span, lanes, creating, height, feed, coarse.current];
    canvas.invalidate();
  });
</script>

<div class="wrap">
  <canvas
    bind:this={element}
    style:height={`${height}px`}
    aria-label="Segment track"
    {@attach canvas.attach}
    {@attach scrollsPage(() => hold.busy || pinch.pinching)}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={end}
    onpointercancel={end}
    onlostpointercapture={end}
    onwheel={wheel}
    onpointerleave={() => (readout = { text: "", flip: false })}
  ></canvas>
  {#if readout.text}<span class={["readout", { flip: readout.flip }]}>{readout.text}</span>{/if}
</div>
<ZoomBar
  label="the track"
  zoom={span.zoom}
  max={maxSpanZoom(ledCount)}
  onzoom={zoomBy}
  onfit={() => (zoomed = WHOLE)}
/>

<style>
  .wrap {
    position: relative;
  }

  canvas {
    display: block;
    width: 100%;
    cursor: crosshair;
    touch-action: pan-y;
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
