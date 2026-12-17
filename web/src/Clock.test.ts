import { describe, expect, it } from "vitest";
import { fitRecent } from "./Clock";
const minute = 60000,
  day = 1440 * minute;
const now = 200 * day;
const change = (age: number) => ({ kind: "change", recorded_at_ms: now - age });
describe("Fit recent", () => {
  it("opens a new project with five minutes of space", () => {
    expect(fitRecent(now, now, [])).toBe(5 * minute);
    expect(fitRecent(now, now - 5 * minute, [change(minute)])).toBe(5 * minute);
  });
  it("fits weekly events and ignores transient activity", () => {
    const weekly = Array.from({ length: 24 }, (_, i) => change(i * 7 * day));
    const moves = Array.from({ length: 22 }, (_, i) => ({
      ...change(i * minute),
      kind: "presence",
    }));
    expect(fitRecent(now, 0, [...moves, ...weekly])).toBe(56 * day);
  });
  it("uses eight distinct times and keeps recurring history in range", () => {
    const dense = Array.from({ length: 8 }, (_, i) => change(i * minute));
    expect(fitRecent(now, 0, [...dense, ...dense, change(45 * day)])).toBe(
      15 * minute,
    );
    expect(fitRecent(now, 0, [change(2), change(90 * day)])).toBe(112 * day);
  });
});
