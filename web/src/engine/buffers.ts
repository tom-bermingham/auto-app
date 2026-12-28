import { apps, H, W, type Box, type Point, type Rect } from "./spatial";
import type { PeerInfo, Preview } from "./protocol";

export type Remote = PeerInfo & {
  pos?: Point;
  target?: Point;
  kind: number;
  items: Preview[];
};
export type Wire = {
  id: string;
  target: Point;
  reason?: string;
  snap?: string;
};
export class Interaction {
  selected = new Set<string>();
  edge = "";
  hover = { id: "", part: "" };
  marquee?: Rect;
  wire?: Wire;
  guideX?: number;
  guideY?: number;
  dragId?: string;
}

// 12 32-bit words, using integer attributes for masks and packed counts.
export class Nodes {
  f: Float32Array;
  u: Uint32Array;
  flashes: Float64Array;
  lo = Infinity;
  hi = 0;
  constructor(boxes: Box[], states: Record<string, any>) {
    this.f = new Float32Array(boxes.length * 12);
    this.u = new Uint32Array(this.f.buffer);
    this.flashes = new Float64Array(boxes.length).fill(-Infinity);
    boxes.forEach((b, i) => {
      const p = i * 12,
        s = states[b.id] ?? {};
      this.f.set([b.pos_x, b.pos_y, W, H], p);
      this.u[p + 4] =
        (Math.max(0, apps.indexOf(b.app_id)) << 4) |
        (b.enabled === false ? 4096 : 0);
      this.f[p + 6] = 1;
      this.u[p + 7] = 65536 + (b.app_id === "timer" ? 0 : 1);
      this.state(i, s);
    });
  }
  dirty(i: number) {
    this.lo = Math.min(this.lo, i);
    this.hi = Math.max(this.hi, i + 1);
  }
  state(i: number, s: any) {
    const p = i * 12;
    if ((this.u[p + 4] & 15) !== s.state && (s.state === 5 || s.state === 6))
      this.flashes[i] = performance.now();
    this.u[p + 4] =
      (this.u[p + 4] & 0x13f0) |
      (s.state ?? 0) |
      (s.state === 3 ? 1024 : 0) |
      (s.app_flags & 0x80 ? 2048 : 0) |
      (s.draft_asset_count ? 8192 : 0);
    this.f[p + 5] = s.progress ?? -1;
    this.u[p + 9] = (s.gen_seq & 65535) | (s.file_count << 16);
    this.dirty(i);
  }
  sync(
    i: number,
    point: Point,
    id: string,
    ui: Interaction,
    peer: number,
    now: number,
  ) {
    const p = i * 12,
      u = this.u,
      f = this.f,
      hot = ui.hover.id === id;
    const bits =
      (u[p + 4] & ~768) | (ui.selected.has(id) ? 256 : 0) | (hot ? 512 : 0);
    const input =
      ui.wire?.snap === id
        ? ui.wire.reason
          ? -1
          : 1
        : +(hot && ui.hover.part === "input");
    const output = +(ui.wire?.id === id || (hot && ui.hover.part === "output"));
    const age = Math.min(1, (now - this.flashes[i]) / 1000);
    if (
      f[p] !== Math.fround(point.x) ||
      f[p + 1] !== Math.fround(point.y) ||
      u[p + 4] !== bits ||
      f[p + 6] !== age ||
      u[p + 8] !== peer ||
      f[p + 10] !== input ||
      f[p + 11] !== output
    ) {
      f[p] = point.x;
      f[p + 1] = point.y;
      u[p + 4] = bits;
      f[p + 6] = age;
      u[p + 8] = peer;
      f[p + 10] = input;
      f[p + 11] = output;
      this.dirty(i);
    }
  }
}

// Additional pulses on a busy edge retain independent ages and intensities.
export class PulseRing {
  private ring: {
    id: string;
    start: number;
    intensity: number;
    kind: number;
  }[] = [];
  private cursor = 0;
  push(id: string, kind: number, intensity: number) {
    this.ring[this.cursor] = { id, kind, intensity, start: performance.now() };
    this.cursor = (this.cursor + 1) % 2048;
  }
  visit(
    now: number,
    draw: (id: string, kind: number, t: number, intensity: number) => void,
  ) {
    let live = false;
    for (const p of this.ring) {
      const t = Math.max(0, (now - p.start) / 600);
      if (t > 1.35) continue;
      live = true;
      draw(p.id, p.kind, t, p.intensity * Math.exp(-t * 0.3));
    }
    if (!live) {
      this.cursor = 0;
      this.ring.length = 0;
    }
    return live;
  }
}
