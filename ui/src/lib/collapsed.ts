// Which cards are folded, under the studio's key so that a browser keeps them.
const KEY = "studio.collapsedCards";

function read(): Record<string, unknown> {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? "null");
    return saved && typeof saved === "object" ? (saved as Record<string, unknown>) : {};
  } catch {
    return {};
  }
}

export function isCollapsed(card: string, otherwise = false): boolean {
  const saved = read()[card];
  return saved === undefined ? otherwise : Boolean(saved);
}

export function setCollapsed(card: string, collapsed: boolean): void {
  try {
    localStorage.setItem(KEY, JSON.stringify({ ...read(), [card]: collapsed }));
  } catch {
    // Storage is unavailable: the card still folds, it just isn't remembered
  }
}
