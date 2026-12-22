<!-- The room from above: drag lights, or a line's ends. -->
<script lang="ts">
  import { createDrawing, fitCanvas } from "../render/canvas";
  import { tolerance } from "./paint";
  import { capture, createHold, localPos, noDrag, type StartDrag } from "./pointer";
  import {
    drawRoom,
    drawTargets,
    hitZone,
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
    startDrag?: StartDrag;
  }

  let { bounds, reference, targets, selected, onselect, onchange, startDrag = noDrag }: Props = $props();

  let element: HTMLCanvasElement;
  let drag: { hit: Hit; original: Target; from: { x: number; y: number } } | null = null;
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
  }

  function down(event: PointerEvent): void {
    if (event.button !== 0 || hold.busy) return;
    const { x, y } = localPos(event);
    const v = current();
    const hit = hitZone(v, targets, selected, x, y, tolerance(event.pointerType));
    onselect(hit?.id ?? null);
    const target = targets.find((t) => t.id === hit?.id);
    if (!hit || !target) return;
    hold.take(event.pointerId, startDrag);
    capture(event);
    drag = { hit, original: target, from: toRoom(v, x, y) };
  }

  function move(event: PointerEvent): void {
    if (hold.busy && !hold.owns(event.pointerId)) return;
    const { x, y } = localPos(event);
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
    if (!hold.owns(event.pointerId)) return;
    drag = null;
    hold.drop();
  }
  const canvas = createDrawing(draw);
  $effect(() => {
    // What the drawing reads
    void [bounds, reference, targets, selected];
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
