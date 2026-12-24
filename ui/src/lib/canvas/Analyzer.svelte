<!-- The spectrum with its segment boxes: drag edges and lines, or draw a new box. -->
<script lang="ts">
  import { coarse } from "../layout";
  import { createLayer, createDrawing, fitCanvas } from "../render/canvas";
  import { createPress } from "../gestures/longpress";
  import { clamp, type Segment } from "../logic/segment";
  import {
    boxFromDrag,
    CURSORS,
    dbBase,
    dragSegment,
    drawAnalyzer,
    drawGrid,
    geometry,
    hitAnalyzer,
    PART_LABELS,
    xf,
    yd,
    type Drag,
    type Geometry,
    type NewBox,
  } from "./analyzer";
  import type { Feed } from "./feed";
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
    /** The end of a drag that changed a segment. */
    oncommit?: () => void;
    oncreate: (box: NewBox) => void;
    startDrag?: StartDrag;
  }

  let { segments, selected, feed, onselect, onchange, oncommit, oncreate, startDrag = noDrag }: Props = $props();

  const grid = createLayer();
  let readout = $state({ text: "", flip: false });
  let drag: Drag | null = null;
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
    });
  }

  function down(event: PointerEvent): void {
    if (event.button !== 0 || hold.busy) return;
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
  const canvas = createDrawing(draw, () => feed.watch);
  $effect(() => {
    // What the drawing reads
    void [segments, selected, creating, feed, coarse.current];
    canvas.invalidate();
  });
</script>

<div class="wrap">
  <canvas
    bind:this={element}
    aria-label="Spectrum with the segments' frequency and level boxes"
    {@attach canvas.attach}
    {@attach scrollsPage(() => hold.busy)}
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
