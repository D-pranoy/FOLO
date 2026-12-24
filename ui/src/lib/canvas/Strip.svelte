<!-- The LED strip as it shows now, with its glow; a press selects the segment under it. -->
<script lang="ts">
  import { createLayer, createDrawing, fitCanvas } from "../render/canvas";
  import { createLedRow } from "../render/leds";
  import type { Segment } from "../logic/segment";
  import type { Feed } from "./feed";
  import { roundRect } from "./paint";
  import { localPos } from "./pointer";
  import { covering, drawLedShapes, ledGeometry, nextAt, PAD } from "./track";

  interface Props {
    segments: readonly Segment[];
    selected: string | null;
    ledCount: number;
    feed: Feed;
    onselect: (id: string) => void;
  }

  let { segments, selected, ledCount, feed, onselect }: Props = $props();

  const shapes = createLayer();
  const row = createLedRow();
  let readout = $state({ text: "", flip: false });
  let element: HTMLCanvasElement;
  let glow: HTMLCanvasElement;

  function draw(): void {
    const { ctx, width, height } = fitCanvas(element);
    const halo = fitCanvas(glow);
    const g = ledGeometry(width, ledCount);
    const cells = feed.leds();
    ctx.clearRect(0, 0, width, height);
    halo.ctx.clearRect(0, 0, halo.width, halo.height);
    ctx.drawImage(
      shapes(element, String(g.n), (c) => drawLedShapes(c, g, height)),
      0,
      0,
      width,
      height,
    );
    if (cells) {
      // The colours go only onto the LED shapes
      const colours = row.paint(cells.pixels, cells.count);
      ctx.imageSmoothingEnabled = false;
      ctx.globalCompositeOperation = "source-atop";
      ctx.drawImage(colours, PAD, 0, g.n * g.cw, height);
      ctx.globalCompositeOperation = "source-over";
      halo.ctx.imageSmoothingEnabled = false;
      halo.ctx.drawImage(colours, PAD, 14, g.n * g.cw, halo.height - 28);
    }
    const seg = segments.find((s) => s.id === selected);
    if (seg) {
      const x0 = g.x(seg.start);
      const x1 = g.x(Math.min(seg.end, g.n - 1) + 1);
      ctx.strokeStyle = "rgba(255,255,255,0.75)";
      ctx.lineWidth = 1.5;
      roundRect(ctx, x0 + 0.75, 3.75, x1 - x0 - 1.5, height - 7.5, 5);
      ctx.stroke();
    }
  }

  const ledAt = (event: MouseEvent): number => ledGeometry(element.clientWidth, ledCount).index(localPos(event).x);

  function press(event: MouseEvent): void {
    const next = nextAt(segments, ledAt(event), selected);
    if (next) onselect(next);
  }

  function hover(event: PointerEvent): void {
    const led = ledAt(event);
    const names = covering(segments, led).map((s) => s.name);
    readout = {
      text: names.length ? `LED ${led} · ${names.join(", ")}` : `LED ${led}`,
      flip: localPos(event).x > element.clientWidth * 0.55,
    };
    element.style.cursor = names.length ? "pointer" : "default";
  }
  const canvas = createDrawing(draw, () => feed.watch);
  $effect(() => {
    // What the drawing reads
    void [segments, selected, ledCount, feed];
    canvas.invalidate();
  });
</script>

<div class="wrap">
  <canvas class="glow" bind:this={glow} aria-hidden="true"></canvas>
  <!-- An image, not a tab stop: the segment list selects by keyboard. A click focuses it, for Delete -->
  <!-- svelte-ignore a11y_no_interactive_element_to_noninteractive_role -->
  <canvas
    bind:this={element}
    role="img"
    tabindex="-1"
    data-segments
    aria-label="LED strip"
    {@attach canvas.attach}
    onclick={press}
    onpointermove={hover}
    onpointerleave={() => (readout = { text: "", flip: false })}
  ></canvas>
  {#if readout.text}<span class={["readout", { flip: readout.flip }]}>{readout.text}</span>{/if}
</div>

<style>
  .wrap {
    position: relative;
    height: 44px;
    margin-bottom: 8px;
  }

  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }

  .glow {
    inset: -14px 0;
    height: calc(100% + 28px);
    filter: blur(12px) saturate(1.3);
    opacity: 0.85;
    pointer-events: none;
  }

  .readout {
    position: absolute;
    bottom: 4px;
    right: 14px;
    z-index: 1;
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
