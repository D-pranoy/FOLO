/**
 * Saves the number being typed, as leaving its field does. WebKit doesn't do it
 * by itself for a field that is taken off the page.
 */
export function commitTyped(within: Element = document.body): void {
  const field = document.activeElement;
  if (field instanceof HTMLInputElement && within.contains(field)) field.blur();
}
