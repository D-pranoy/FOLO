import { afterEach, beforeEach, expect, test, vi } from "vitest";

import { createPress, LONG_PRESS_MS } from "./longpress";
import { pulledShut } from "./pull";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

test("a press that stays put fires once, and says so for its click", () => {
  const press = createPress();
  const fire = vi.fn();
  press.down(1, 10, 10, fire);
  press.move(1, 14, 12);
  expect(press.waiting(1)).toBe(true);
  expect(press.waiting(2)).toBe(false);
  vi.advanceTimersByTime(LONG_PRESS_MS - 1);
  expect(fire).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1);
  expect(fire).toHaveBeenCalledOnce();
  expect(press.fired).toBe(true);
  expect(press.waiting(1)).toBe(false);
  // The next press is a tap again
  press.down(1, 10, 10, fire);
  press.cancel();
  vi.runAllTimers();
  expect(fire).toHaveBeenCalledOnce();
  expect(press.fired).toBe(false);
});

test("scrolling, letting go early and a second finger are no long press", () => {
  const press = createPress();
  const fire = vi.fn();
  press.down(1, 10, 10, fire);
  press.move(1, 10, 25);
  vi.runAllTimers();
  press.down(1, 10, 10, fire);
  press.cancel();
  vi.runAllTimers();
  press.down(1, 10, 10, fire);
  press.down(2, 90, 10, fire);
  vi.runAllTimers();
  expect(fire).not.toHaveBeenCalled();
});

test("what the browser opened itself doesn't open again", () => {
  const press = createPress();
  const fire = vi.fn();
  press.down(1, 10, 10, fire);
  press.done();
  vi.runAllTimers();
  expect(fire).not.toHaveBeenCalled();
  expect(press.fired).toBe(true);
  press.reset();
  expect(press.fired).toBe(false);
});

test("a sheet closes on a long pull or a flick down, not on a nudge or a push up", () => {
  expect(pulledShut(200, 900, 500)).toBe(true);
  expect(pulledShut(60, 80, 500)).toBe(true);
  expect(pulledShut(60, 900, 500)).toBe(false);
  expect(pulledShut(8, 1, 500)).toBe(false);
  expect(pulledShut(-300, 100, 500)).toBe(false);
});
