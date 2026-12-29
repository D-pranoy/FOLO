<!-- The spectrum with its segment boxes: drag edges and lines, move them with the arrow keys, or draw a new box. -->
<script lang="ts">
  import { coarse } from "../layout";
  import { createLayer, createDrawing, fitCanvas } from "../render/canvas";
  import { createPress } from "../gestures/longpress";
  import { clamp, type Segment } from "../logic/segment";
  import {
    boxFromDrag,
    CURSORS,
    dbBase,
    describePart,
    dragSegment,
    drawAnalyzer,
    drawGrid,
    geometry,
    hitAnalyzer,
    nudgeSegment,
    PART_LABELS,
    PARTS,
    xf,
    yd,
    type Drag,
    type Geometry,
    type NewBox,
    type Part,
  } from "./analyzer";
  import CanvasHelp from "./CanvasHelp.svelte";
  import type { Feed } from "./feed";
  import { createEditing } from "./editing.svelte";
  import { around, canvasKey, ENDED, isArrow, KEYS, type Arrow } from "./keys";
  import { fmtHz, tolerance } from "./paint";
  import { capture, createHold, localPos, noDrag, type StartDrag } from "./pointer";
  import { scrollsPage } from "./touch";

  interface Props {
    segments: readonly Segment[];
    selected: string | null;
    feed: Feed;
    onselect: (id: string) => void;
    /** A segment as a drag has it now. */
    onchange: (segment: Segment) => void;
    /** The end of a drag that changed a segment, by pointer or by key. */
    oncommit?: () => void;
    oncreate: (box: NewBox) => void;
    startDrag?: StartDrag;
  }

  let { segments, selected, feed, onselect, onchange, oncommit, oncreate, startDrag = noDrag }: Props = $props();

  const grid = createLayer();
  let readout = $state({ text: "", flip: false });
  let drag: Drag | null = null;
  // The part the arrow keys move; another segment starts with its whole box
  let picked = $state.raw<{ id: string | null; part: Part }>({ id: null, part: "move" });
  const grip = $derived(picked.id === selected ? picked.part : "move");
  const editing = createEditing();
  let said = $state("");
  let creating = $state.raw<{ sx: number; sy: number; x: number; y: number } | null>(null);
  const hold = createHold();
  // Leaving the page mid-drag ends it too
  $effect(() => hold.drop);
  /** A finger on an empty part: it scrolls the page, and draws once held. */
  const press = createPress();
  $effect(() => press.cancel);
  let element: HTMLCanvasElement;

  const sizes = (): Geometry => geometry(element.clientWidth, element.clientHeight);

  function draw(): void {
    const { ctx, width, height } = fitCanvas(element);
    const g = geometry(width, height);
    ctx.clearRect(0, 0, width, height);
    ctx.drawImage(
      grid(element, "grid", (c) => drawGrid(c, g)),
      0,
      0,
      width,
      height,
    );
    drawAnalyzer(ctx, g, {
      segments,
      selected,
      levels: feed.levels(),
      spectrum: feed.spectrum(),
      creating,
      touch: coarse.current,
      grip: editing.on ? grip : null,
    });
  }

  function down(event: PointerEvent): void {
    if (event.button !== 0) return;
    // Also ends the drag of an arrow key that is still down, or whose release never came
    release();
    editing.stop();
    // So that Enter says anew what the keys move
    said = "";
    if (hold.busy) return;
    const { x, y } = localPos(event);
    const hit = hitAnalyzer(sizes(), segments, selected, feed.levels(), x, y, tolerance(event.pointerType));
    const create = (): void => {
      if (hold.take(event.pointerId, startDrag)) creating = { sx: x, sy: y, x, y };
    };
    if (!hit && event.pointerType === "touch") {
      press.down(event.pointerId, event.clientX, event.clientY, create);
      return;
    }
    capture(event);
    if (hit) {
      if (!hold.take(event.pointerId, startDrag)) return;
      onselect(hit.segment.id);
      picked = { id: hit.segment.id, part: hit.part };
      drag = {
        part: hit.part,
        original: { ...hit.segment },
        base: dbBase(hit.segment, feed.levels()),
        x,
        y,
      };
      if (hit.part === "move") element.style.cursor = "grabbing";
    } else create();
  }

  function move(event: PointerEvent): void {
    press.move(event.pointerId, event.clientX, event.clientY);
    if (hold.busy && !hold.owns(event.pointerId)) return;
    const { x, y } = localPos(event);
    const g = sizes();
    const inside = x >= g.x0 && x <= g.x0 + g.w && y >= g.y0 && y <= g.y0 + g.h;
    const busy = drag || creating;
    const hit = busy ? null : hitAnalyzer(g, segments, selected, feed.levels(), x, y, tolerance(event.pointerType));
    if (!busy) element.style.cursor = hit ? CURSORS[hit.part] : "crosshair";
    const at = inside ? `${fmtHz(xf(g, x))} · ${Math.round(yd(g, y))} dB` : "";
    readout = {
      text: at && hit ? `${at} · ${hit.segment.name} ${PART_LABELS[hit.part]}` : at,
      flip: x > element.clientWidth * 0.55,
    };
    if (drag) onchange(dragSegment(g, drag, x, y));
    else if (creating) {
      creating = { ...creating, x: clamp(x, g.x0, g.x0 + g.w), y: clamp(y, g.y0, g.y0 + g.h) };
    }
  }

  function end(event: PointerEvent): void {
    if (press.waiting(event.pointerId)) press.cancel();
    if (!hold.owns(event.pointerId)) return;
    element.style.cursor = "crosshair";
    if (drag) {
      drag = null;
      oncommit?.();
    } else if (creating) {
      const { sx, sy, x, y } = creating;
      creating = null;
      const box = boxFromDrag(sizes(), sx, sy, x, y);
      if (box && event.type !== "pointercancel") oncreate(box);
    }
    hold.drop();
  }

  const current = $derived(segments.find((s) => s.id === selected));

  function tell(text: string): void {
    said = text;
    readout = { text, flip: false };
  }

  function arrow(step: Arrow): boolean {
    const segment = segments.find((s) => s.id === selected);
    if (!segment) return item(1);
    // A held key is one drag
    if (!hold.owns(KEYS)) {
      if (!hold.take(KEYS, startDrag)) return true;
      drag = { part: grip, original: { ...segment }, base: 0, x: 0, y: 0 };
    }
    const next = nudgeSegment(segment, grip, step);
    onchange(next);
    tell(describePart(next, grip));
    return true;
  }

  function release(): void {
    if (!hold.owns(KEYS)) return;
    drag = null;
    oncommit?.();
    hold.drop();
  }

  function begin(): boolean {
    const segment = segments.find((s) => s.id === selected);
    if (!segment) return item(1);
    tell(describePart(segment, grip));
    return true;
  }

  function part(): boolean {
    release();
    const segment = segments.find((s) => s.id === selected);
    if (!segment) return item(1);
    const next = around(PARTS, grip, 1) ?? "move";
    picked = { id: selected, part: next };
    tell(describePart(segment, next));
    return true;
  }

  function item(by: 1 | -1): boolean {
    release();
    const next = around(segments, segments.find((s) => s.id === selected) ?? null, by);
    if (!next) return false;
    onselect(next.id);
    tell(describePart(next, "move"));
    return true;
  }

  function cancel(): boolean {
    if (drag || creating) {
      if (drag) onchange(drag.original);
      drag = creating = null;
      element.style.cursor = "crosshair";
      readout = { text: "", flip: false };
      hold.drop();
      return true;
    }
    if (grip === "move" || !editing.on) return false;
    picked = { id: null, part: "move" };
    said = "Whole box";
    readout = { text: "", flip: false };
    return true;
  }

  function ended(): void {
    said = ENDED;
    readout = { text: "", flip: false };
  }

  const help = $props.id();
  const canvas = createDrawing(draw, () => feed.watch);
  $effect(() => {
    // What the drawing reads
    void [segments, selected, creating, feed, coarse.current, grip, editing.on];
    canvas.invalidate();
  });
</script>

<div class="wrap">
  <!-- The arrow keys are the canvas's own, which `application` tells screen readers -->
  <!-- svelte-ignore a11y_no_interactive_element_to_noninteractive_role -->
  <canvas
    bind:this={element}
    class={{ ring: editing.shown, clicked: editing.waiting && !editing.shown }}
    tabindex="0"
    role="application"
    data-segments
    aria-label="Spectrum with the segments' frequency and level boxes"
    aria-describedby={`${help} ${help}-now`}
    {@attach canvas.attach}
    {@attach scrollsPage(() => hold.busy)}
    onfocus={() => editing.focus(element)}
    onblur={() => {
      release();
      editing.blur(element);
      readout = { text: "", flip: false };
    }}
    onkeydown={(event) => canvasKey(event, editing, { begin, arrow, part, item, cancel, ended })}
    onkeyup={(event) => isArrow(event.key) && release()}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={end}
    onpointercancel={end}
    onlostpointercapture={end}
    onpointerleave={() => (readout = { text: "", flip: false })}
  ></canvas>
  {#if readout.text}<span class={["readout", { flip: readout.flip }]}>{readout.text}</span>{/if}
  <CanvasHelp
    id={help}
    now={current
      ? `Selected: ${current.name}, ${grip === "move" ? "whole box" : PART_LABELS[grip]}`
      : "Nothing selected"}
    {editing}
    {said}
    hint="Arrow keys move the box, Shift takes bigger steps. Enter picks an edge or line. Page Up and Page Down change the segment."
  />
</div>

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
    height: 340px;
  }

  canvas {
    display: block;
    width: 100%;
    height: 100%;
    cursor: crosshair;
    touch-action: pan-y;
  }

  .readout {
    position: absolute;
    top: 6px;
    right: 14px;
    padding: 2px 8px;
    background: var(--glass-solid);
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    font: 12px var(--mono);
    pointer-events: none;
  }

  .flip {
    right: auto;
    left: 50px;
  }

  @media (max-width: 599.98px) {
    .wrap {
      height: 240px;
    }
  }
</style>
