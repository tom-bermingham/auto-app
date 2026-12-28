/** Continuous camera: pan + exponential zoom with no discrete LOD cutoffs. */

export type Camera = {
  x: number;
  y: number;
  zoom: number;
};

export const ZOOM_MIN = 0.12;
export const ZOOM_MAX = 3.2;

export function clampZoom(z: number): number {
  return Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, z));
}

/** Zoom about a screen-space point (sx, sy) by multiplicative factor. */
export function zoomAt(
  cam: Camera,
  sx: number,
  sy: number,
  factor: number,
): Camera {
  const next = clampZoom(cam.zoom * factor);
  const ratio = next / cam.zoom;
  return {
    zoom: next,
    x: sx - (sx - cam.x) * ratio,
    y: sy - (sy - cam.y) * ratio,
  };
}

export function panBy(cam: Camera, dx: number, dy: number): Camera {
  return { ...cam, x: cam.x + dx, y: cam.y + dy };
}

/** Screen → world. */
export function toWorld(cam: Camera, sx: number, sy: number): { x: number; y: number } {
  return {
    x: (sx - cam.x) / cam.zoom,
    y: (sy - cam.y) / cam.zoom,
  };
}

/** World → screen. */
export function toScreen(cam: Camera, wx: number, wy: number): { x: number; y: number } {
  return {
    x: wx * cam.zoom + cam.x,
    y: wy * cam.zoom + cam.y,
  };
}

/** Fit content bounds into a viewport with padding. */
export function fitCamera(
  bounds: { minX: number; minY: number; maxX: number; maxY: number },
  vw: number,
  vh: number,
  pad = 80,
  maxZoom = 1.15,
): Camera {
  const bw = Math.max(1, bounds.maxX - bounds.minX);
  const bh = Math.max(1, bounds.maxY - bounds.minY);
  const zoom = clampZoom(
    Math.min((vw - pad * 2) / bw, (vh - pad * 2) / bh, maxZoom),
  );
  const cx = (bounds.minX + bounds.maxX) / 2;
  const cy = (bounds.minY + bounds.maxY) / 2;
  return {
    zoom,
    x: vw / 2 - cx * zoom,
    y: vh / 2 - cy * zoom,
  };
}

/** Focus a world-space box at a target zoom, centered in the viewport. */
export function focusBox(
  box: { pos_x: number; pos_y: number; w?: number; h?: number },
  vw: number,
  vh: number,
  targetZoom = 1.2,
): Camera {
  const w = box.w ?? 280;
  const h = box.h ?? 148;
  const zoom = clampZoom(targetZoom);
  const cx = box.pos_x + w / 2;
  const cy = box.pos_y + h / 2;
  return {
    zoom,
    x: vw / 2 - cx * zoom,
    y: vh / 2 - cy * zoom,
  };
}

/** Wheel delta → smooth zoom factor (trackpads and mice). */
export function wheelZoomFactor(deltaY: number, deltaMode: number): number {
  const dy = deltaMode === 1 ? deltaY * 16 : deltaMode === 2 ? deltaY * 800 : deltaY;
  return Math.exp(-dy * 0.0016);
}
