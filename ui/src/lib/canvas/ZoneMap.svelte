<!-- The room from above: drag lights, a line's points or the reference object, or draw a line. -->
<script lang="ts">
  import { createDrawing, fitCanvas } from "../render/canvas";
  import { tolerance } from "./paint";
  import { capture, createHold, localPos, noDrag, type StartDrag } from "./pointer";
  import {
    drawDrawn,
    drawRoom,
    drawTargets,
    hitReference,
    hitZone,
    inRoom,
    movePoint,
    moveTarget,
    toRoom,
    view,
    type Bounds,
    type Hit,
    type Reference,
    type Target,
  } from "./zonemap";

  interface Props {
    bounds: Bounds;
    reference: Reference;
    targets: readonly Target[];
    selected: string | null;
    onselect: (id: string | null) => void;
    onchange: (target: Target) => void;
    /** The reference object dragged; without it, it stays where it is. */
    onreference?: (reference: Reference) => void;
    /** Takes the next drag as a line drawn from its first element, and not as a move. */
    ondraw?: ((points: { x: number; y: number }[]) => void) | undefined;
    startDrag?: StartDrag;
  }

  let {
    bounds,
    reference,
    targets,
    selected,
    onselect,
    onchange,
    onreference,
    ondraw,
    startDrag = noDrag,
  }: Props = $props();

  let element: HTMLCanvasElement;
  let drag: { hit: Hit; original: Target; from: { x: number; y: number } } | null = null;
  let shifting: { original: Reference; from: { x: number; y: number } } | null = null;
  let drawn = $state.raw<{ x: number; y: number }[] | null>(null);
  const hold = createHold();
  // Leaving the page mid-drag ends it too
  $effect(() => hold.drop);

  const current = () => view(element.clientWidth, element.clientHeight, bounds);

  function draw(): void {
    const { ctx, width, height } = fitCanvas(element);
    const v = view(width, height, bounds);
    ctx.clearRect(0, 0, width, height);
    drawRoom(ctx, v, reference);
    drawTargets(ctx, v, targets, selected);
    if (drawn) drawDrawn(ctx, v, drawn);
  }

  function down(event: PointerEvent): void {
    if (event.button !== 0 || hold.busy) return;
    const { x, y } = localPos(event);
    const v = current();
    if (ondraw) {
      hold.take(event.pointerId, startDrag);
      capture(event);
      drawn = [toRoom(v, x, y)];
      return;
    }
    const hit = hitZone(v, targets, selected, x, y, tolerance(event.pointerType));
    onselect(hit?.id ?? null);
    const target = targets.find((t) => t.id === hit?.id);
    if (!hit && onreference && hitReference(v, reference, x, y, tolerance(event.pointerType))) {
      hold.take(event.pointerId, startDrag);
      capture(event);
      shifting = { original: reference, from: toRoom(v, x, y) };
      return;
    }
    if (!hit || !target) return;
    hold.take(event.pointerId, startDrag);
    capture(event);
    drag = { hit, original: target, from: toRoom(v, x, y) };
  }

  function move(event: PointerEvent): void {
    if (hold.busy && !hold.owns(event.pointerId)) return;
    const { x, y } = localPos(event);
    const v = current();
    const to = toRoom(v, x, y);
    if (drawn) {
      drawn = [...drawn, to];
      return;
    }
    if (shifting) {
      const { original, from } = shifting;
      const at = { x: original.position.x + to.x - from.x, y: original.position.y + to.y - from.y };
      onreference?.({ ...original, position: { ...original.position, ...inRoom(bounds, at) } });
      return;
    }
    if (!drag) {
      const reach = tolerance(event.pointerType);
      const over =
        hitZone(v, targets, selected, x, y, reach) || (onreference && hitReference(v, reference, x, y, reach));
      element.style.cursor = ondraw ? "crosshair" : over ? "grab" : "default";
      return;
    }
    element.style.cursor = "grabbing";
    onchange(
      drag.hit.point >= 0
        ? movePoint(drag.original, drag.hit.point, to)
        : moveTarget(drag.original, to.x - drag.from.x, to.y - drag.from.y),
    );
  }

  function end(event: PointerEvent): void {
    if (!hold.owns(event.pointerId)) return;
    const line = drawn;
    drag = shifting = drawn = null;
    hold.drop();
    if (line && event.type === "pointerup") ondraw?.(line);
  }
  const canvas = createDrawing(draw);
  $effect(() => {
    // What the drawing reads
    void [bounds, reference, targets, selected, drawn];
    canvas.invalidate();
  });
</script>

<canvas
  bind:this={element}
  aria-label="Map of the zone's lights, seen from above"
  {@attach canvas.attach}
  onpointerdown={down}
  onpointermove={move}
  onpointerup={end}
  onpointercancel={end}
  onlostpointercapture={end}
></canvas>

<style>
  canvas {
    display: block;
    width: 100%;
    height: 340px;
    touch-action: none;
  }
</style>
