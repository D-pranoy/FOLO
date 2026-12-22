// Live bars, dots and labels: moved by transform or opacity only, and written
// to the DOM only when they change (docs/specs/visual-design.md#performance-rules).

const written = new WeakMap<object, Map<string, string>>();

function changed(element: object, what: string, value: string): boolean {
  let values = written.get(element);
  if (!values) written.set(element, (values = new Map()));
  if (values.get(what) === value) return false;
  values.set(what, value);
  return true;
}

type Styled = Pick<HTMLElement, "style">;

const share = (fraction: number): number => Math.min(1, Math.max(0, fraction || 0));

export function setTransform(element: Styled, transform: string): void {
  if (changed(element, "transform", transform)) element.style.transform = transform;
}

/** A bar filling `fraction` of its track; its CSS sets the transform origin. */
export function setBar(element: Styled, fraction: number, axis: "X" | "Y" = "X"): void {
  setTransform(element, `scale${axis}(${share(fraction).toFixed(3)})`);
}

/** A mark or span starting at `from` of its track, `size` long (CSS: width 100%, origin left). */
export function setSpan(element: Styled, from: number, size?: number): void {
  const move = `translateX(${(share(from) * 100).toFixed(2)}%)`;
  setTransform(element, size === undefined ? move : `${move} scaleX(${share(size).toFixed(3)})`);
}

export function setOpacity(element: Styled, opacity: number): void {
  const value = share(opacity).toFixed(2);
  if (changed(element, "opacity", value)) element.style.opacity = value;
}

export function setText(element: Pick<Node, "textContent">, text: string): void {
  if (changed(element, "text", text)) element.textContent = text;
}
