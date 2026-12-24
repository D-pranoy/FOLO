<!-- The room from above: move lights, or a line's points, by dragging or with the arrow keys. -->
<script lang="ts">
  import { createDrawing, fitCanvas } from "../render/canvas";
  import CanvasHelp from "./CanvasHelp.svelte";
  import { createEditing } from "./editing.svelte";
  import { around, canvasKey, ENDED, isArrow, KEYS, type Arrow } from "./keys";
  import { tolerance } from "./paint";
  import { capture, createHold, localPos, noDrag, type StartDrag } from "./pointer";
  import {
    describePlace,
    drawRoom,
    drawTargets,
    hitZone,
    moveInside,
    movePoint,
    nudgeTarget,
    partName,
    partsOf,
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
  // The part the arrow keys move; another light starts with the whole of it
  let picked = $state.raw<{ id: string | null; point: number }>({ id: null, point: -1 });
  const current = $derived(targets.find((t) => t.id === selected));
  const grip = $derived(
    current && picked.id === selected && partsOf(current).includes(picked.point) ? picked.point : -1,
  );
  const editing = createEditing();
  let said = $state("");
  const hold = createHold();
  // Leaving the page mid-drag ends it too
  $effect(() => hold.drop);

  const room = () => view(element.clientWidth, element.clientHeight, bounds);

  function draw(): void {
    const { ctx, width, height } = fitCanvas(element);
    const v = view(width, height, bounds);
    ctx.clearRect(0, 0, width, height);
    drawRoom(ctx, v, reference);
    drawTargets(ctx, v, targets, selected, editing.on ? grip : -1);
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
    const v = room();
    const hit = hitZone(v, targets, selected, x, y, tolerance(event.pointerType));
    onselect(hit?.id ?? null);
    const target = targets.find((t) => t.id === hit?.id);
    if (!hit || !target) return;
    picked = { id: hit.id, point: hit.point };
    hold.take(event.pointerId, startDrag);
    capture(event);
    drag = { hit, original: target, from: toRoom(v, x, y) };
  }

  function move(event: PointerEvent): void {
    if (hold.busy && !hold.owns(event.pointerId)) return;
    const { x, y } = localPos(event);
    const v = room();
    if (!drag) {
      element.style.cursor = hitZone(v, targets, selected, x, y, tolerance(event.pointerType)) ? "grab" : "default";
      return;
    }
    element.style.cursor = "grabbing";
    const to = toRoom(v, x, y);
    onchange(
      drag.hit.point >= 0
        ? movePoint(drag.original, drag.hit.point, to)
        : moveInside(drag.original, to.x - drag.from.x, to.y - drag.from.y, bounds),
    );
  }

  function end(event: PointerEvent): void {
    if (!hold.owns(event.pointerId)) return;
    drag = null;
    hold.drop();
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
    said = describePlace(current, grip);
    return true;
  }

  function part(): boolean {
    release();
    if (!current) return item(1);
    const next = around(partsOf(current), grip, 1) ?? -1;
    picked = { id: selected, point: next };
    said = describePlace(current, next);
    return true;
  }

  function item(by: 1 | -1): boolean {
    release();
    const next = around(targets, current ?? null, by);
    if (!next) return false;
    onselect(next.id);
    said = describePlace(next, -1);
    return true;
  }

  function cancel(): boolean {
    if (drag) {
      onchange(drag.original);
      drag = null;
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
    void [bounds, reference, targets, selected, grip, editing.on];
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
  ></canvas>
  <CanvasHelp
    id={help}
    now={current ? `Selected: ${current.name}, ${partName(current, grip) || "whole light"}` : "Nothing selected"}
    {editing}
    {said}
    hint="Arrow keys move the light by 5 cm, Shift by 50 cm. Enter picks a point of a line. Page Up and Page Down change the light."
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
  }

  canvas {
    display: block;
    width: 100%;
    height: 340px;
    touch-action: none;
  }
</style>
