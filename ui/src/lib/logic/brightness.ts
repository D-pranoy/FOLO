// The brightness sliders are perceptual: LEDs look far brighter than their
// output level, so the slider position p maps to an output scale of p^2.2.
import { clamp } from "./segment";

export const BRIGHTNESS_GAMMA = 2.2;

/** Output scale (0-1) of a slider position (0-100). */
export const scaleFromPercent = (percent: number): number => Math.pow(clamp(percent, 0, 100) / 100, BRIGHTNESS_GAMMA);

/** Slider position (0-100) of an output scale (0-1). */
export const percentFromScale = (scale: number): number => Math.round(Math.pow(scale, 1 / BRIGHTNESS_GAMMA) * 100);
