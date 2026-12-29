// Where focus goes when what had it is gone (docs/architecture/ui.md#accessibility).
import { tick } from "svelte";
import type { Attachment } from "svelte/attachments";
import { on } from "svelte/events";

/**
 * The start of what the page shows, marked `data-page-start`: the open section
 * (`PageStart`), or the title of the wizard that has the page to itself.
 */
export const pageStart = (): HTMLElement | null => document.querySelector<HTMLElement>("[data-page-start]");

/** Whether nothing has focus: the element that had it left the page. */
export const focusLost = (): boolean => !document.activeElement || document.activeElement === document.body;

type Finder = () => HTMLElement | null | undefined;

/** The title of the open sheet or the wizard (Wizard.svelte) around an element: a sheet makes the page behind it inert. */
function titleAround(element: Element | null): Finder {
  const around = element?.closest("dialog, .wizard");
  return () =>
    around?.isConnected && !around.matches("dialog:not([open])") ? around.querySelector<HTMLElement>("h2") : null;
}

/**
 * Notes what has focus now. The returned function, called after a change that
 * may have removed or disabled it, focuses the first that is there of: the
 * given elements, the one that had it, the title of the sheet or wizard it was
 * in, the start of the page. Without focus to begin with (a
 * press in Safari gives a button none) nothing moves, nor scrolls.
 */
export function holdFocus(): (...finders: Finder[]) => Promise<void> {
  const from = focusLost() ? null : (document.activeElement as HTMLElement);
  const title = titleAround(from);
  return async (...finders) => {
    await tick();
    for (const find of [...finders, () => from, title, pageStart]) {
      if (!from || !focusLost()) return;
      const element = find();
      if (element?.isConnected) element.focus();
    }
  };
}

/** `holdFocus` for a change made just now, which the page doesn't show yet. */
export const rescueFocus = (...finders: Finder[]): Promise<void> => holdFocus()(...finders);

/** Focuses the first heading in `root`, which takes no Tab stop from it. */
export function focusHeading(root: ParentNode | null | undefined): void {
  const heading = root?.querySelector<HTMLElement>("h1, h2, h3");
  if (!heading) return;
  // A heading with a button in it (a card's) has that to focus
  const inner = heading.querySelector<HTMLElement>("button");
  if (!inner) heading.tabIndex = -1;
  (inner ?? heading).focus();
}

/**
 * For something that opens in place: focus goes to what `first` finds in it,
 * and back to what had it before once it closes, unless it went elsewhere.
 * Escape anywhere in it closes it, unless something inside took the key: `on`
 * keeps the order of Svelte's own handlers, which `addEventListener` runs before.
 */
export function opened(first: string, close: () => void): Attachment<HTMLElement> {
  return (element) => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    element.querySelector<HTMLElement>(first)?.focus();
    const key = (event: KeyboardEvent): void => {
      if (event.key !== "Escape" || event.defaultPrevented || event.isComposing) return;
      event.preventDefault();
      close();
    };
    const unlisten = on(element, "keydown", key);
    return () => {
      unlisten();
      const had = element.contains(document.activeElement);
      void tick().then(() => {
        if ((had || focusLost()) && opener?.isConnected) opener.focus();
      });
    };
  };
}
