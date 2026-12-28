<!--
  The room from above: move lights or a line's points by dragging or with the arrow
  keys, drag the reference object, or draw a line.
-->
<script lang="ts">
  import { coarse } from "../layout";
  import { createDrawing, fitCanvas } from "../render/canvas";
  import CanvasHelp from "./CanvasHelp.svelte";
  import { createEditing } from "./editing.svelte";
  import { around, canvasKey, ENDED, isArrow, KEYS, type Arrow } from "./keys";
  import { tolerance } from "./paint";
  import { capture, createHold, localPos, noDrag, type StartDrag } from "./pointer";
  import {
    describePlace,
    drawDrawn,
    drawRoom,
    drawTargets,
    hitReference,
    hitZone,
    HOME,
    inRoom,
    moveInside,
    movePoint,
    nudgeTarget,
    outline,
    partName,
    partsOf,
    toRoom,
    toScreen,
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
  // The part the arrow keys move; another light starts with the whole of it
  let picked = $state.raw<{ id: string | null; point: number }>({ id: null, point: -1 });
  const current = $derived(targets.find((t) => t.id === selected));
  const grip = $derived(
    current && picked.id === selected && partsOf(current).includes(picked.point) ? picked.point : -1,
  );
  const editing = createEditing();
  let said = $state("");
  let shifting: { original: Reference; from: { x: number; y: number } } | null = null;
  let drawn = $state.raw<{ x: number; y: number }[] | null>(null);
  const hold = createHold();
  // Leaving the page mid-drag ends it too
  $effect(() => hold.drop);

  const pinch = createPinch();
  let camera = $state.raw(HOME);
  /** A press on the empty floor, which pans a zoomed map: the place under the pointer. */
  let pan: { id: number; room: Point; from: Point; moved: boolean } | null = null;
  /** What was selected when the first finger landed. */
  let kept: string | null = null;

  const room = () => view(element.clientWidth, element.clientHeight, bounds, camera);
  /** Not snapped, unlike `toRoom`. */
  const placeAt = ({ x, y }: Point): Point => {
    const v = room();
    return { x: (x - v.cx) / v.scale, y: (v.cy - y) / v.scale };
  };

  /** Zooms, keeping `place` at `at`. */
  function zoomTo(zoom: number, place: Point, at: Point): void {
    camera = cameraAt(element.clientWidth, element.clientHeight, bounds, zoom, place, at);
  }

  function zoomBy(factor: number): void {
    const middle = { x: element.clientWidth / 2, y: element.clientHeight / 2 };
    const points = current ? outline(current).points : [];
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
    if (shifting && shifting.original !== reference) onreference?.(shifting.original);
    drag = pan = shifting = drawn = null;
    if (selected !== kept) onselect(kept);
    hold.drop();
  }

  function draw(): void {
    const { ctx, width, height } = fitCanvas(element);
    const v = view(width, height, bounds, camera);
    ctx.clearRect(0, 0, width, height);
    drawRoom(ctx, v, reference);
    drawTargets(ctx, v, targets, selected, coarse.current, editing.on ? grip : -1);
    if (drawn) drawDrawn(ctx, v, drawn);
  }

  function down(event: PointerEvent): void {
    if (event.button !== 0) return;
    // Also ends the drag of an arrow key that is still down, or whose release never came
    release();
    editing.stop();
    // So that Enter says anew what the keys move
    said = "";
    const { x, y } = localPos(event);
    if (event.pointerType === "touch" && pinch.down(event.pointerId, { x, y })) return abandon();
    kept = selected;
    if (hold.busy || pan) return;
    const v = room();
    if (ondraw) {
      hold.take(event.pointerId, startDrag);
      capture(event);
      drawn = [toRoom(v, x, y)];
      return;
    }
    const hit = hitZone(v, targets, selected, x, y, tolerance(event.pointerType));
    const onReference = !hit && !!onreference && hitReference(v, reference, x, y, tolerance(event.pointerType));
    if (!hit && !onReference) {
      capture(event);
      pan = { id: event.pointerId, room: placeAt({ x, y }), from: { x, y }, moved: false };
      return;
    }
    onselect(hit?.id ?? null);
    const target = targets.find((t) => t.id === hit?.id);
    if (onReference) {
      hold.take(event.pointerId, startDrag);
      capture(event);
      shifting = { original: reference, from: toRoom(v, x, y) };
      return;
    }
    if (!hit || !target) return;
    picked = { id: hit.id, point: hit.point };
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
    const v = room();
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
        : moveInside(drag.original, to.x - drag.from.x, to.y - drag.from.y, bounds),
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
    const line = drawn;
    drag = shifting = drawn = null;
    hold.drop();
    if (line && event.type === "pointerup") ondraw?.(line);
  }

  /** The part that the keys moved or picked (-1 is all of it), brought back into a zoomed view. */
  function reveal(target: Target, part: number): void {
    const { points } = outline(target);
    const place = points[Math.max(0, part)];
    if (camera.zoom <= 1 || !place) return;
    const [x, y] = toScreen(room(), place);
    const [wide, high] = [element.clientWidth, element.clientHeight];
    if (x < 0 || x > wide || y < 0 || y > high) zoomTo(camera.zoom, place, { x: wide / 2, y: high / 2 });
  }

  function arrow(step: Arrow): boolean {
    if (!current) return item(1);
    // A held key is one drag
    if (!hold.owns(KEYS)) {
      if (!hold.take(KEYS, startDrag)) return true;
      drag = { hit: { id: current.id, point: grip }, original: current, from: { x: 0, y: 0 } };
    }
    const next = nudgeTarget(current, grip, step, bounds);
    onchange(next);
    reveal(next, grip);
    said = describePlace(next, grip);
    return true;
  }

  function release(): void {
    if (!hold.owns(KEYS)) return;
    drag = null;
    hold.drop();
  }

  function begin(): boolean {
    if (!current) return item(1);
    reveal(current, grip);
    said = describePlace(current, grip);
    return true;
  }

  function part(): boolean {
    release();
    if (!current) return item(1);
    const next = around(partsOf(current), grip, 1) ?? -1;
    picked = { id: selected, point: next };
    reveal(current, next);
    said = describePlace(current, next);
    return true;
  }

  function item(by: 1 | -1): boolean {
    release();
    const next = around(targets, current ?? null, by);
    if (!next) return false;
    onselect(next.id);
    reveal(next, -1);
    said = describePlace(next, -1);
    return true;
  }

  function cancel(): boolean {
    if (drag || shifting || drawn) {
      if (drag) onchange(drag.original);
      if (shifting) onreference?.(shifting.original);
      drag = shifting = drawn = null;
      element.style.cursor = "default";
      hold.drop();
    } else if (editing.on && grip >= 0) {
      picked = { id: null, point: -1 };
      said = "Whole light";
    } else if (selected && !editing.on) {
      onselect(null);
      said = "No light selected";
    } else return false;
    return true;
  }

  function ended(): void {
    said = ENDED;
  }

  const help = $props.id();
  const canvas = createDrawing(draw);
  $effect(() => {
    // What the drawing reads
    void [bounds, reference, targets, selected, drawn, camera, coarse.current, grip, editing.on];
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
    aria-label="Map of the zone's lights, seen from above"
    aria-describedby={`${help} ${help}-now`}
    {@attach canvas.attach}
    {@attach scrollsPage(() => hold.busy || pinch.pinching || (!!pan && camera.zoom > 1))}
    onfocus={() => editing.focus(element)}
    onblur={() => {
      release();
      editing.blur(element);
    }}
    onkeydown={(event) => canvasKey(event, editing, { begin, arrow, part, item, cancel, ended })}
    onkeyup={(event) => isArrow(event.key) && release()}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={end}
    onpointercancel={end}
    onlostpointercapture={end}
    onwheel={wheel}
  ></canvas>
  <CanvasHelp
    id={help}
    now={current ? `Selected: ${current.name}, ${partName(current, grip) || "whole light"}` : "Nothing selected"}
    {editing}
    {said}
    hint="Arrow keys move the light by 5 cm, Shift by 50 cm. Enter picks a point of a line. Page Up and Page Down change the light."
  />
</div>
<ZoomBar label="the map" zoom={camera.zoom} max={MAX_MAP_ZOOM} onzoom={zoomBy} onfit={() => (camera = HOME)} />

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
    height: clamp(280px, 45vh, 520px);
    touch-action: pan-y;
  }
</style>
