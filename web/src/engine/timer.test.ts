import { expect, test } from "vitest";
import { secondsUntilTick } from "./timer";

test("canvas countdown follows the scheduler's UTC phase and units", () => {
  const config = { interval_seconds: 900, offset_seconds: 120 };
  expect(secondsUntilTick({}, 0)).toBe(900);
  expect(secondsUntilTick(config, 119999)).toBe(1);
  expect(secondsUntilTick(config, 120000)).toBe(900);
  expect(secondsUntilTick(config, 1019000)).toBe(1);
  expect(
    secondsUntilTick(
      { interval_ms: 5000, offset_ms: 500, anchor_utc_ms: 10000 },
      0,
    ),
  ).toBe(11);
});
