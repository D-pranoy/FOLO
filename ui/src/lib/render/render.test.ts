import { describe, expect, it, vi } from "vitest";

import { setBar, setOpacity, setSpan, setText } from "./bars";
import { createLayer, fitCanvas } from "./canvas";
import { createLedRow, toRgba } from "./leds";
import { createScheduler } from "./scheduler";

function manual() {
  const due: (() => void)[] = [];
  const scheduler = createScheduler((frame) => due.push(frame));
  return { due, scheduler, run: () => due.splice(0).forEach((frame) => frame()) };
}

describe("the frame scheduler", () => {
  it("asks for no frame at rest", () => {
    const t = manual();
    t.scheduler.invalidate();
    expect(t.due).toHaveLength(0);
    t.scheduler.add(() => undefined);
    t.run();
    expect(t.due).toHaveLength(0);
  });

  it("draws once a frame however often it is invalidated, and only what is invalid", () => {
    const t = manual();
    const first = vi.fn();
    const second = vi.fn();
    const job = t.scheduler.add(first);
    t.scheduler.add(second);
    t.run();
    job.invalidate();
    job.invalidate();
    expect(t.due).toHaveLength(1);
    t.run();
    expect(first).toHaveBeenCalledTimes(2);
    expect(second).toHaveBeenCalledTimes(1);
    t.scheduler.invalidate();
    t.run();
    expect(first).toHaveBeenCalledTimes(3);
    expect(second).toHaveBeenCalledTimes(2);
  });

  it("draws in the next frame what a drawing invalidates", () => {
    const t = manual();
    let left = 1;
    const draw = vi.fn(() => {
      if (left--) job.invalidate();
    });
    const job = t.scheduler.add(draw);
    t.run();
    expect(draw).toHaveBeenCalledTimes(1);
    t.run();
    expect(draw).toHaveBeenCalledTimes(2);
    expect(t.due).toHaveLength(0);
  });

  it("drops disposed jobs and survives a broken one", () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const t = manual();
    const gone = vi.fn();
    const after = vi.fn();
    t.scheduler.add(() => {
      throw new Error("broken");
    });
    const job = t.scheduler.add(gone);
    t.scheduler.add(after);
    job.dispose();
    job.invalidate();
    t.run();
    expect(gone).not.toHaveBeenCalled();
    expect(after).toHaveBeenCalledOnce();
    expect(error).toHaveBeenCalledOnce();
    error.mockRestore();
  });
});

function fakeCanvas(width = 100, height = 50) {
  const ctx = { setTransform: vi.fn(), createImageData: vi.fn(), putImageData: vi.fn() };
  ctx.createImageData.mockImplementation((w: number) => ({ width: w, data: new Uint8ClampedArray(w * 4) }));
  return { clientWidth: width, clientHeight: height, width: 0, height: 0, getContext: () => ctx, ctx };
}
const element = (canvas: ReturnType<typeof fakeCanvas>): HTMLCanvasElement => canvas as unknown as HTMLCanvasElement;

describe("canvases", () => {
  it("fit the element at the screen's density", () => {
    const canvas = fakeCanvas();
    expect(fitCanvas(element(canvas), 2)).toMatchObject({ width: 100, height: 50 });
    expect([canvas.width, canvas.height]).toEqual([200, 100]);
    expect(canvas.ctx.setTransform).toHaveBeenCalledWith(2, 0, 0, 2, 0, 0);
  });

  it("redraw a static layer only for a new size or key", () => {
    const target = fakeCanvas();
    const draw = vi.fn();
    const layer = createLayer(() => element(fakeCanvas()));
    fitCanvas(element(target), 1);
    layer(element(target), "30", draw, 1);
    layer(element(target), "30", draw, 1);
    expect(draw).toHaveBeenCalledTimes(1);
    layer(element(target), "61", draw, 1);
    target.clientWidth = 120;
    fitCanvas(element(target), 1);
    layer(element(target), "61", draw, 1);
    layer(element(target), "61", draw, 2);
    expect(draw).toHaveBeenCalledTimes(4);
  });
});

describe("LED rows", () => {
  it("take every pixel format and leave unlit cells transparent", () => {
    for (const pixels of [
      new Uint8Array([255, 128, 0, 0, 0, 0]),
      new Uint16Array([65535, 32896, 0, 0, 0, 0]),
      new Float32Array([255, 128.9, -3, 0, 0, 0]),
    ]) {
      const out = new Uint8ClampedArray(8);
      toRgba(pixels, 2, out);
      expect(Array.from(out.slice(0, 2))).toEqual([255, pixels instanceof Float32Array ? 129 : 128]);
      expect(out[2]).toBe(0);
      expect(out[3]).toBe(255);
      expect(out[7]).toBe(0);
    }
  });

  it("are one pixel high and as wide as the LEDs", () => {
    const canvas = fakeCanvas();
    const row = createLedRow(() => element(canvas));
    row.paint(new Uint8Array(9), 3);
    row.paint(new Uint8Array(9), 3);
    expect([canvas.width, canvas.height]).toEqual([3, 1]);
    expect(canvas.ctx.createImageData).toHaveBeenCalledTimes(1);
    expect(canvas.ctx.putImageData).toHaveBeenCalledTimes(2);
  });
});

describe("live elements", () => {
  it("are moved by transform and opacity, and written only on change", () => {
    let writes = 0;
    const style = new Proxy({} as Record<string, string>, {
      set(target, key: string, value: string) {
        writes++;
        target[key] = value;
        return true;
      },
    });
    const node = { style: style as unknown as CSSStyleDeclaration };
    setBar(node, 0.5);
    setBar(node, 0.5001);
    expect(writes).toBe(1);
    expect(style.transform).toBe("scaleX(0.500)");
    setBar(node, 7, "Y");
    expect(style.transform).toBe("scaleY(1.000)");
    setSpan(node, 0.25, 0.5);
    expect(style.transform).toBe("translateX(25.00%) scaleX(0.500)");
    setOpacity(node, 0.2);
    setOpacity(node, 0.201);
    expect(style.opacity).toBe("0.20");
    expect(writes).toBe(4);

    const label = { textContent: "" };
    setText(label, "120 BPM");
    label.textContent = "";
    setText(label, "120 BPM");
    expect(label.textContent).toBe("");
  });
});
