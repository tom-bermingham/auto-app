import { describe, expect, it } from "vitest";
import {
  fitRecent,
  formatProjectTime,
  fromZoneDateTimeInput,
  sameCalendarDay,
  toZoneDateTimeInput,
} from "./Clock";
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
describe("Project time formatting across timezones", () => {
  it("formats a UTC project viewed from a New York browser across midnight with explicit date and zone", () => {
    // 2026-12-18T00:15:30Z is 2026-12-17 19:15:30 in America/New_York (crosses midnight).
    const instant = Date.UTC(2026, 11, 18, 0, 15, 30);
    expect(sameCalendarDay(instant, "UTC", "America/New_York")).toBe(false);
    const formatted = formatProjectTime(instant, "UTC", {
      seconds: true,
      browserZone: "America/New_York",
    });
    expect(formatted).toContain("18 Dec");
    expect(formatted).toContain("00:15:30");
    expect(formatted).toContain("UTC");
  });
  it("round-trips date-time picker values in both UTC and IANA zones", () => {
    const instant = Date.UTC(2026, 11, 18, 0, 15, 30, 250);
    const utcInput = toZoneDateTimeInput(instant, "UTC");
    expect(utcInput).toBe("2026-12-18T00:15:30.250");
    expect(fromZoneDateTimeInput(utcInput, "UTC")).toBe(instant);

    const nyInput = toZoneDateTimeInput(instant, "America/New_York");
    expect(nyInput).toBe("2026-12-17T19:15:30.250");
    expect(fromZoneDateTimeInput(nyInput, "America/New_York")).toBe(instant);
  });
});
