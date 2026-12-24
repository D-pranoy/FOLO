<!-- The lane track: move and resize segments by pointer, key or button, or draw a new one on a row. -->
<script lang="ts">
  import { createLayer, createDrawing, fitCanvas } from "../render/canvas";
  import type { Segment } from "../logic/segment";
  import CanvasHelp from "./CanvasHelp.svelte";
  import type { Feed } from "./feed";
  import { createEditing } from "./editing.svelte";
  import { around, canvasKey, ENDED, isArrow, KEYS, type Arrow } from "./keys";
  import { capture, createHold, localPos, noDrag, type StartDrag } from "./pointer";
  import {
    computeLanes,
    describeTrack,
    dragTrack,
    drawLevelBars,
    drawTrackLayer,
    hitTrack,
    laneAt,
    ledGeometry,
    nudgeTrack,
    PARTS,
    rowOf,
    settle,
    shiftRow,
    trackHeight,
    trackKey,
    type Dragged,
    type Lanes,
    type Part,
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
    /** The end of a drag, by pointer or by key: every segment with its row. */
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

  const PART_NAMES: Record<Part, string> = { move: "whole segment", start: "first LED", end: "last LED" };

  const layer = createLayer();
  let readout = $state({ text: "", flip: false });
  let drag: (TrackDrag & { now: Dragged | null }) | null = null;
  let dragLanes = $state.raw<Lanes | null>(null);
  let creating = $state.raw<{ a: number; b: number; row: number; lanes: Lanes } | null>(null);
  // The part the arrow keys move; another segment starts with all of it
  let picked = $state.raw<{ id: string | null; part: Part }>({ id: null, part: "move" });
  const grip = $derived(picked.id === selected ? picked.part : "move");
  const editing = createEditing();
  let said = $state("");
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
      grip: editing.on ? grip : null,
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
    // Also ends the drag of an arrow key that is still down, or whose release never came
    release();
    editing.stop();
    // So that Enter says anew what the keys move
    said = "";
    if (!hold.take(event.pointerId, startDrag)) return;
    const { x, y } = localPos(event);
    const g = leds();
    const now = computeLanes(segments);
    const hit = hitTrack(g, now, segments, selected, x, y, event.pointerType === "touch");
    capture(event);
    if (hit) {
      onselect(hit.segment.id);
      picked = { id: hit.segment.id, part: hit.part };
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

  const current = $derived(segments.find((s) => s.id === selected));

  function tell(text: string): void {
    said = text;
    readout = { text, flip: false };
  }

  const clear = (): void => void (readout = { text: "", flip: false });

  function arrow(step: Arrow): boolean {
    if (!current) return item(1);
    if (grip === "move" && step.y) {
      row(step.y === 1 ? -1 : 1);
      tell(said);
      return true;
    }
    // A held key is one drag
    if (!hold.owns(KEYS)) {
      if (!hold.take(KEYS, startDrag)) return true;
      const base = computeLanes(segments);
      drag = { part: grip, original: { ...current }, base, x: 0, now: null };
      dragLanes = base;
    }
    if (!drag) return true;
    const segment = nudgeTrack(Math.max(1, ledCount), current, grip, step);
    drag.now = { segment, row: rowOf(drag.base, segment.id), lanes: drag.base };
    onchange(segment);
    tell(describeTrack(segment, grip, drag.now.row));
    return true;
  }

  function release(): void {
    if (!hold.owns(KEYS)) return;
    const done = drag;
    drag = null;
    dragLanes = null;
    if (done?.now) {
      const { segment, row } = done.now;
      const next = settle(segments, done.base, segment, row);
      oncommit(next);
      // Over another segment it goes to a row of its own
      const lane = next.find((s) => s.id === segment.id)?.lane ?? row;
      if (lane !== row) tell(describeTrack(segment, "move", lane));
    }
    hold.drop();
  }

  /** The buttons' move: one LED, there and then. */
  function step(by: 1 | -1): void {
    if (!current || hold.busy) return;
    const segment = nudgeTrack(Math.max(1, ledCount), current, "move", { x: by, y: 0, coarse: false });
    const base = computeLanes(segments);
    const next = settle(segments, base, segment, rowOf(base, segment.id));
    if (segment.start !== current.start) oncommit(next);
    // Over another segment it goes to a row of its own
    said = describeTrack(segment, "move", rowOf(computeLanes(next), segment.id));
  }

  /** The next row up (-1) or down (1) where the segment fits. */
  function row(by: 1 | -1): void {
    release();
    if (!current || hold.busy) return;
    const next = shiftRow(segments, current.id, by);
    if (next) oncommit(next);
    const at = rowOf(computeLanes(next ?? segments), current.id);
    // Not on the canvas: a button's press has no way to clear it there
    said = next ? describeTrack(current, "move", at) : `${current.name}: no row to go to, row ${at + 1}`;
  }

  function begin(): boolean {
    if (!current) return item(1);
    tell(describeTrack(current, grip, rowOf(lanes, current.id)));
    return true;
  }

  function part(): boolean {
    release();
    if (!current) return item(1);
    const next = around(PARTS, grip, 1) ?? "move";
    picked = { id: selected, part: next };
    tell(describeTrack(current, next, rowOf(lanes, current.id)));
    return true;
  }

  function item(by: 1 | -1): boolean {
    release();
    const next = around(segments, current ?? null, by);
    if (!next) return false;
    onselect(next.id);
    tell(describeTrack(next, "move", rowOf(lanes, next.id)));
    return true;
  }

  function cancel(): boolean {
    if (drag || creating) {
      if (drag) onchange(drag.original);
      drag = dragLanes = creating = null;
      element.style.cursor = "crosshair";
      clear();
      hold.drop();
      return true;
    }
    if (grip === "move" || !editing.on) return false;
    picked = { id: null, part: "move" };
    said = "Whole segment";
    clear();
    return true;
  }

  function ended(): void {
    said = ENDED;
    clear();
  }

  const help = $props.id();
  const canvas = createDrawing(draw, () => feed.watch);
  $effect(() => {
    // What the drawing reads
    void [segments, selected, ledCount, lanes, creating, height, feed, grip, editing.on];
    canvas.invalidate();
  });
</script>

<div class="wrap">
  <!-- The arrow keys are the canvas's own, which `application` tells screen readers -->
  <!-- svelte-ignore a11y_no_interactive_element_to_noninteractive_role -->
  <canvas
    bind:this={element}
    class={{ ring: editing.shown, clicked: editing.waiting && !editing.shown }}
    style:height={`${height}px`}
    tabindex="0"
    role="application"
    data-segments
    aria-label="Segment track"
    aria-describedby={`${help} ${help}-now`}
    {@attach canvas.attach}
    onfocus={() => editing.focus(element)}
    onblur={() => {
      release();
      editing.blur(element);
      clear();
    }}
    onkeydown={(event) => canvasKey(event, editing, { begin, arrow, part, item, cancel, ended })}
    onkeyup={(event) => isArrow(event.key) && release()}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={end}
    onpointercancel={end}
    onlostpointercapture={end}
    onpointerleave={clear}
  ></canvas>
  {#if readout.text}<span class={["readout", { flip: readout.flip }]}>{readout.text}</span>{/if}
  <CanvasHelp
    id={help}
    now={current ? `Selected: ${current.name}, ${PART_NAMES[grip]}` : "Nothing selected"}
    {editing}
    {said}
    below
    hint="Left and right move the segment, Shift by 10 LEDs. Up and down change its row. Enter picks an end. Page Up and Page Down change the segment."
  />
</div>
{#if current}
  <!-- Never disabled, which would drop the focus of the one being pressed -->
  <div class="moves" role="group" aria-label={`Move ${current.name}`}>
    <button type="button" class="btn" aria-disabled={current.start <= 0} onclick={() => step(-1)}>
      <span aria-hidden="true">←</span> Left
    </button>
    <button type="button" class="btn" aria-disabled={current.end >= ledCount - 1} onclick={() => step(1)}>
      <span aria-hidden="true">→</span> Right
    </button>
    <button type="button" class="btn" aria-disabled={!shiftRow(segments, current.id, -1)} onclick={() => row(-1)}>
      <span aria-hidden="true">↑</span> Row up
    </button>
    <button type="button" class="btn" aria-disabled={!shiftRow(segments, current.id, 1)} onclick={() => row(1)}>
      <span aria-hidden="true">↓</span> Row down
    </button>
  </div>
{/if}

<style>
  /* Also when Enter started it after a click, which gives no focus ring by itself */
  .ring {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  /* Nor does one from an earlier Tab stay, which would say that the keys edit */
  .clicked {
    outline: none;
  }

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

  .moves {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .moves [aria-disabled="true"] {
    opacity: 0.45;
    cursor: default;
  }
</style>
