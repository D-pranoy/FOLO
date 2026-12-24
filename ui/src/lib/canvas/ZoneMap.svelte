<!-- The room from above: drag lights, or a line's ends. -->
<script lang="ts">
  import { coarse } from "../layout";
  import { createDrawing, fitCanvas } from "../render/canvas";
  import { tolerance } from "./paint";
  import { capture, createHold, localPos, noDrag, type StartDrag } from "./pointer";
  import {
    drawRoom,
    drawTargets,
    HOME,
    hitZone,
    movePoint,
    moveTarget,
    outline,
    toRoom,
    view,
    type Bounds,
    type Hit,
    type Reference,
    type Target,
  } from "./zonemap";
  import { scrollsPage } from "./touch";
  import { cameraAt, createPinch, MAX_MAP_ZOOM, wheelFactor, type Point } from "./zoom";
  import ZoomBar from "./ZoomBar.svelte";

  interface Props {
    bounds: Bounds;
    reference: Reference;
    targets: readonly Target[];
    selected: string | null;
    onselect: (id: string | null) => void;
    onchange: (target: Target) => void;
    startDrag?: StartDrag;
  }

  let { bounds, reference, targets, selected, onselect, onchange, startDrag = noDrag }: Props = $props();

  let element: HTMLCanvasElement;
  let drag: { hit: Hit; original: Target; from: { x: number; y: number } } | null = null;
  const hold = createHold();
  // Leaving the page mid-drag ends it too
  $effect(() => hold.drop);

  const pinch = createPinch();
  let camera = $state.raw(HOME);
  /** A press on the empty floor, which pans a zoomed map: the place under the pointer. */
  let pan: { id: number; room: Point; from: Point; moved: boolean } | null = null;
  /** What was selected when the first finger landed. */
  let kept: string | null = null;

  const current = () => view(element.clientWidth, element.clientHeight, bounds, camera);
  /** Not snapped, unlike `toRoom`. */
  const placeAt = ({ x, y }: Point): Point => {
    const v = current();
    return { x: (x - v.cx) / v.scale, y: (v.cy - y) / v.scale };
  };

  /** Zooms, keeping the place `room` at `at`. */
  function zoomTo(zoom: number, room: Point, at: Point): void {
    camera = cameraAt(element.clientWidth, element.clientHeight, bounds, zoom, room, at);
  }

  function zoomBy(factor: number): void {
    const middle = { x: element.clientWidth / 2, y: element.clientHeight / 2 };
    const target = targets.find((t) => t.id === selected);
    const points = target ? outline(target).points : [];
    const mean = (axis: "x" | "y"): number => points.reduce((sum, p) => sum + p[axis], 0) / points.length;
    zoomTo(camera.zoom * factor, points.length ? { x: mean("x"), y: mean("y") } : placeAt(middle), middle);
  }

  function wheel(event: WheelEvent): void {
    if (!event.ctrlKey || hold.busy) return;
    event.preventDefault();
    const at = localPos(event);
    zoomTo(camera.zoom * wheelFactor(event.deltaY), placeAt(at), at);
  }

  /** Two fingers zoom instead: what the first had begun is taken back. */
  function abandon(): void {
    const before = drag?.original;
    if (before && targets.find((t) => t.id === before.id) !== before) onchange(before);
    drag = pan = null;
    if (selected !== kept) onselect(kept);
    hold.drop();
  }

  function draw(): void {
    const { ctx, width, height } = fitCanvas(element);
    const v = view(width, height, bounds, camera);
    ctx.clearRect(0, 0, width, height);
    drawRoom(ctx, v, reference);
    drawTargets(ctx, v, targets, selected, coarse.current);
  }

  function down(event: PointerEvent): void {
    if (event.button !== 0) return;
    const { x, y } = localPos(event);
    if (event.pointerType === "touch" && pinch.down(event.pointerId, { x, y })) return abandon();
    kept = selected;
    if (hold.busy || pan) return;
    const v = current();
    const hit = hitZone(v, targets, selected, x, y, tolerance(event.pointerType));
    if (!hit) {
      capture(event);
      pan = { id: event.pointerId, room: placeAt({ x, y }), from: { x, y }, moved: false };
      return;
    }
    onselect(hit.id);
    const target = targets.find((t) => t.id === hit.id);
    if (!target) return;
    hold.take(event.pointerId, startDrag);
    capture(event);
    drag = { hit, original: target, from: toRoom(v, x, y) };
  }

  function move(event: PointerEvent): void {
    const { x, y } = localPos(event);
    const two = pinch.move(event.pointerId, { x, y });
    if (two) return zoomTo(camera.zoom * two.factor, placeAt(two.from), two.to);
    if (pinch.pinching || (hold.busy && !hold.owns(event.pointerId))) return;
    if (pan) {
      if (pan.id !== event.pointerId) return;
      pan.moved ||= Math.hypot(x - pan.from.x, y - pan.from.y) > tolerance(event.pointerType);
      if (pan.moved) zoomTo(camera.zoom, pan.room, { x, y });
      return;
    }
    const v = current();
    if (!drag) {
      element.style.cursor = hitZone(v, targets, selected, x, y, tolerance(event.pointerType)) ? "grab" : "default";
      return;
    }
    element.style.cursor = "grabbing";
    const to = toRoom(v, x, y);
    onchange(
      drag.hit.point >= 0
        ? movePoint(drag.original, drag.hit.point, to)
        : moveTarget(drag.original, to.x - drag.from.x, to.y - drag.from.y),
    );
  }

  function end(event: PointerEvent): void {
    pinch.up(event.pointerId);
    if (pan?.id === event.pointerId) {
      // A press that didn't move deselects; one the page scrolled with is cancelled
      if (!pan.moved && event.type === "pointerup") onselect(null);
      pan = null;
    }
    if (!hold.owns(event.pointerId)) return;
    drag = null;
    hold.drop();
  }
  const canvas = createDrawing(draw);
  $effect(() => {
    // What the drawing reads
    void [bounds, reference, targets, selected, camera, coarse.current];
    canvas.invalidate();
  });
</script>

<canvas
  bind:this={element}
  aria-label="Map of the zone's lights, seen from above"
  {@attach canvas.attach}
  {@attach scrollsPage(() => hold.busy || pinch.pinching || (!!pan && camera.zoom > 1))}
  onpointerdown={down}
  onpointermove={move}
  onpointerup={end}
  onpointercancel={end}
  onlostpointercapture={end}
  onwheel={wheel}
></canvas>
<ZoomBar label="the map" zoom={camera.zoom} max={MAX_MAP_ZOOM} onzoom={zoomBy} onfit={() => (camera = HOME)} />

<style>
  canvas {
    display: block;
    width: 100%;
    height: clamp(280px, 45vh, 520px);
    touch-action: pan-y;
  }
</style>
