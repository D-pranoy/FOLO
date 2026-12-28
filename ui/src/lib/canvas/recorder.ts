// A 2D context for tests that writes down what was drawn, with the state it
// was drawn in.

export interface Drawn {
  call: string;
  args: number[];
  text?: string;
  fill: string;
  stroke: string;
  alpha: number;
  width: number;
  dash: number[];
  /** The path so far, for `fill` and `stroke`. */
  path: [string, ...number[]][];
}

const PATH = new Set(["moveTo", "lineTo", "arc", "arcTo", "rect", "closePath"]);

export function recorder() {
  const drawn: Drawn[] = [];
  const state: Record<string, unknown> = { fillStyle: "", strokeStyle: "", globalAlpha: 1, lineWidth: 1 };
  let dash: number[] = [];
  let path: [string, ...number[]][] = [];
  const own: Record<string, (...args: never[]) => unknown> = {
    beginPath: () => void (path = []),
    setLineDash: (next: number[]) => void (dash = next),
    measureText: (text: string) => ({ width: text.length * 6 }),
    createLinearGradient: () => ({ addColorStop: () => undefined }),
  };
  const ctx = new Proxy(state, {
    get(target, name: string) {
      if (name in target) return target[name];
      return (
        own[name] ??
        ((...args: unknown[]) => {
          if (PATH.has(name)) path.push([name, ...(args as number[])]);
          else {
            const text = typeof args[0] === "string" ? { text: args[0] } : {};
            drawn.push({
              call: name,
              args: args.filter((a) => typeof a === "number"),
              ...text,
              fill: String(target.fillStyle),
              stroke: String(target.strokeStyle),
              alpha: Number(target.globalAlpha),
              width: Number(target.lineWidth),
              dash,
              path,
            });
          }
        })
      );
    },
  }) as unknown as CanvasRenderingContext2D;
  return { ctx, drawn, texts: () => drawn.filter((d) => d.call === "fillText").map((d) => d.text) };
}
