// The breakpoints of styles/layout.css, for what CSS alone can't change
// (docs/architecture/ui.md#responsive-and-touch-rules).
import { MediaQuery } from "svelte/reactivity";

/** One column, with sheets and the bottom navigation. */
export const phone = new MediaQuery("(max-width: 599.98px)");

/** The main pointer is a finger. */
export const coarse = new MediaQuery("(pointer: coarse)");
