import { describe, expect, it } from "vitest";
import { clampZoom, fitCamera, toScreen, toWorld, zoomAt, ZOOM_MAX, ZOOM_MIN } from "./camera";

describe("camera", () => {
  it("clamps zoom continuously without discrete cutoffs", () => {
    expect(clampZoom(0.01)).toBe(ZOOM_MIN);
    expect(clampZoom(99)).toBe(ZOOM_MAX);
    expect(clampZoom(0.37)).toBeCloseTo(0.37);
  });

  it("zooms about a screen point without jumping", () => {
    const cam = { x: 100, y: 80, zoom: 1 };
    const next = zoomAt(cam, 400, 300, 1.25);
    const before = toWorld(cam, 400, 300);
    const after = toWorld(next, 400, 300);
    expect(after.x).toBeCloseTo(before.x);
    expect(after.y).toBeCloseTo(before.y);
    expect(next.zoom).toBeCloseTo(1.25);
  });

  it("round-trips world and screen", () => {
    const cam = { x: 40, y: -20, zoom: 0.8 };
    const s = toScreen(cam, 12, 34);
    const w = toWorld(cam, s.x, s.y);
    expect(w.x).toBeCloseTo(12);
    expect(w.y).toBeCloseTo(34);
  });

  it("fits bounds into the viewport", () => {
    const cam = fitCamera({ minX: 0, minY: 0, maxX: 400, maxY: 200 }, 1440, 900);
    expect(cam.zoom).toBeGreaterThan(0.1);
    expect(cam.zoom).toBeLessThanOrEqual(1.15);
  });
});
