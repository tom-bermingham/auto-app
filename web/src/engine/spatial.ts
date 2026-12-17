export type Point = { x: number; y: number };
export type Rect = Point & { w: number; h: number };
export type Box = {
  id: string;
  app_id: string;
  pos_x: number;
  pos_y: number;
  name: string;
  config_rev: number;
  config: any;
  enabled: boolean;
  fan_in_policy: string;
};
export type Edge = {
  id: string;
  source_box_id: string;
  dest_box_id: string;
  source_port: string;
  dest_port: string;
  kind: string;
  alias: string;
  enabled: boolean;
};
export type Graph = {
  project: { id: string; graph_rev: number };
  boxes: Box[];
  edges: Edge[];
  box_states: Record<string, any>;
};
export const W = 222,
  H = 108;
export const apps = [
  "input_form",
  "asset_table",
  "ai_search",
  "ai_prompt",
  "fetch_data",
  "transform_data",
  "publish_files",
  "timer",
];
export const tags = [
  "INPUT FORM",
  "FILES & TABLE",
  "AI SEARCH",
  "AI PROMPT",
  "FETCH DATA",
  "TRANSFORM",
  "PUBLISH FILES",
  "TIMER",
];
export const clamp = (x: number, min: number, max: number) =>
  Math.max(min, Math.min(max, x));
export const rect = (a: Point, b: Point) => ({
  x: Math.min(a.x, b.x),
  y: Math.min(a.y, b.y),
  w: Math.abs(b.x - a.x),
  h: Math.abs(b.y - a.y),
});
export const contains = (r: Rect, p: Point) =>
  p.x >= r.x && p.x <= r.x + r.w && p.y >= r.y && p.y <= r.y + r.h;
export const intersects = (a: Rect, b: Rect) =>
  a.x <= b.x + b.w && a.y <= b.y + b.h && a.x + a.w >= b.x && a.y + a.h >= b.y;
export const output = (a: Point) => ({ x: a.x + W, y: a.y + H / 2 });
export const input = (b: Point) => ({ x: b.x, y: b.y + H / 2 });
export const position = (b: Box) => ({ x: b.pos_x, y: b.pos_y });

export function curve(a: Point, b: Point) {
  const bend = Math.max(
    42,
    Math.abs(b.x - a.x) * 0.48,
    Math.abs(b.y - a.y) * 0.2,
  );
  return [a.x, a.y, a.x + bend, a.y, b.x - bend, b.y, b.x, b.y];
}

function samples(c: number[]) {
  const result = new Float64Array(98);
  for (let i = 0; i <= 48; i++) {
    const t = i / 48,
      s = 1 - t;
    for (let k = 0; k < 2; k++)
      result[i * 2 + k] =
        s * s * s * c[k] +
        3 * t * s * s * c[2 + k] +
        3 * t * t * s * c[4 + k] +
        t * t * t * c[6 + k];
  }
  return result;
}

class Hash {
  private buckets = new Map<string, Set<string>>();
  private keys = new Map<string, Set<string>>();
  private large = new Set<string>();
  private cells(r: Rect, visit: (key: string) => void) {
    const x = Math.floor(r.x / 256),
      y = Math.floor(r.y / 256);
    const w = Math.floor((r.x + r.w) / 256) - x,
      h = Math.floor((r.y + r.h) / 256) - y;
    if (!Number.isFinite(w + h) || (w + 1) * (h + 1) > 2048) return false;
    for (let i = 0; i <= w; i++)
      for (let j = 0; j <= h; j++) visit(`${x + i},${y + j}`);
    return true;
  }
  set(id: string, bounds: Rect[]) {
    this.large.delete(id);
    this.keys.get(id)?.forEach((key) => {
      const bucket = this.buckets.get(key)!;
      bucket.delete(id);
      if (!bucket.size) this.buckets.delete(key);
    });
    const keys = new Set<string>();
    this.keys.set(id, keys);
    for (const r of bounds) {
      if (!this.cells(r, (key) => keys.add(key)) || keys.size > 2048) {
        this.large.add(id);
        keys.clear();
        return;
      }
    }
    keys.forEach((key) => {
      if (!this.buckets.has(key)) this.buckets.set(key, new Set());
      this.buckets.get(key)!.add(id);
    });
  }
  query(r: Rect) {
    const ids = new Set(this.large);
    if (
      !this.cells(r, (key) =>
        this.buckets.get(key)?.forEach((id) => ids.add(id)),
      )
    )
      return new Set(this.keys.keys());
    return ids;
  }
}

export class Spatial {
  boxes = new Map<string, Box>();
  edges = new Map<string, Edge>();
  bounds = new Map<string, Rect>();
  curves = new Map<string, number[]>();
  private lines = new Map<string, Float64Array>();
  private incident = new Map<string, Set<string>>();
  private nodes = new Hash();
  private wires = new Hash();

  constructor(graph: Graph) {
    for (const b of graph.boxes) {
      this.boxes.set(b.id, b);
      this.incident.set(b.id, new Set());
      this.move(b.id, position(b));
    }
    for (const e of graph.edges) {
      if (!this.boxes.has(e.source_box_id) || !this.boxes.has(e.dest_box_id))
        continue;
      this.edges.set(e.id, e);
      this.incident.get(e.source_box_id)!.add(e.id);
      this.incident.get(e.dest_box_id)!.add(e.id);
      this.updateEdge(e);
    }
  }
  private updateEdge(e: Edge) {
    const c = curve(
      output(this.bounds.get(e.source_box_id)!),
      input(this.bounds.get(e.dest_box_id)!),
    );
    const path = samples(c),
      bounds: Rect[] = [];
    for (let i = 2; i < path.length; i += 2)
      bounds.push(
        rect(
          { x: path[i - 2], y: path[i - 1] },
          { x: path[i], y: path[i + 1] },
        ),
      );
    this.curves.set(e.id, c);
    this.lines.set(e.id, path);
    this.wires.set(e.id, bounds);
  }
  move(id: string, p: Point) {
    const r = { x: p.x, y: p.y, w: W, h: H };
    this.bounds.set(id, r);
    this.nodes.set(id, [r]);
    this.incident.get(id)?.forEach((e) => this.updateEdge(this.edges.get(e)!));
  }
  query(r: Rect) {
    return [...this.nodes.query(r)].filter((id) =>
      intersects(r, this.bounds.get(id)!),
    );
  }
  hit(p: Point, radius: number) {
    const area = {
      x: p.x - radius,
      y: p.y - radius,
      w: radius * 2,
      h: radius * 2,
    };
    for (const id of this.query(area).reverse()) {
      const r = this.bounds.get(id)!;
      if (Math.abs(p.y - r.y - H / 2) < radius) {
        if (Math.abs(p.x - r.x - W) < radius) return { id, part: "output" };
        if (
          Math.abs(p.x - r.x) < radius &&
          this.boxes.get(id)!.app_id !== "timer"
        )
          return { id, part: "input" };
      }
      if (contains(r, p))
        return {
          id,
          part:
            this.boxes.size > 80 &&
            Math.hypot(p.x - r.x - W + 23, p.y - r.y - 22) < 14
              ? "run"
              : "box",
        };
    }
    for (const id of this.wires.query(area)) {
      const path = this.lines.get(id)!;
      for (let i = 2; i < path.length; i += 2) {
        const x = path[i - 2],
          y = path[i - 1],
          dx = path[i] - x,
          dy = path[i + 1] - y;
        const t = clamp(
          ((p.x - x) * dx + (p.y - y) * dy) / (dx * dx + dy * dy || 1),
          0,
          1,
        );
        if (Math.hypot(p.x - x - t * dx, p.y - y - t * dy) < radius * 0.65)
          return { id, part: "edge" };
      }
    }
    return { id: "", part: "" };
  }
  link(from: string, to: string) {
    const src = this.boxes.get(from),
      dst = this.boxes.get(to);
    if (!src || !dst) return "Box unavailable";
    const signal = src.app_id === "timer";
    if (dst.app_id === "timer") return "Timers have no inputs";
    if (signal && ["transform_data", "publish_files"].includes(dst.app_id))
      return "Data input required";
    if (!signal && dst.app_id === "asset_table")
      return "Trigger input required";
    const stack = [to],
      seen = new Set<string>();
    while (stack.length) {
      const current = stack.pop()!;
      if (current === from) return "Would create a cycle";
      if (seen.has(current)) continue;
      seen.add(current);
      for (const id of this.incident.get(current)!) {
        const e = this.edges.get(id)!;
        if (e.source_box_id === current) stack.push(e.dest_box_id);
      }
    }
    return {
      op: "create_edge",
      source_box_id: from,
      dest_box_id: to,
      source_port: signal
        ? "tick"
        : src.app_id === "publish_files"
          ? "manifest"
          : "out",
      dest_port: signal ? "trigger" : "in",
      kind: signal ? "trigger" : "data",
    };
  }
}

export class Camera {
  w = 1;
  h = 1;
  x = 0;
  y = 0;
  z = 1;
  tx = 0;
  ty = 0;
  tz = 1;
  private vx = 0;
  private vy = 0;
  private vz = 0;
  private anchor?: Point;
  world(p: Point) {
    return {
      x: this.x + (p.x - this.w / 2) / this.z,
      y: this.y + (p.y - this.h / 2) / this.z,
    };
  }
  screen(p: Point) {
    return {
      x: (p.x - this.x) * this.z + this.w / 2,
      y: (p.y - this.y) * this.z + this.h / 2,
    };
  }
  fit(bounds: Iterable<Rect>) {
    let l = Infinity,
      t = Infinity,
      r = -Infinity,
      b = -Infinity;
    for (const a of bounds) {
      l = Math.min(l, a.x);
      t = Math.min(t, a.y);
      r = Math.max(r, a.x + W);
      b = Math.max(b, a.y + H);
    }
    this.anchor = undefined;
    if (l === Infinity) {
      this.tx = this.ty = 0;
      this.tz = 1;
      return;
    }
    this.tx = (l + r) / 2;
    this.ty = (t + b) / 2;
    this.tz = clamp(
      Math.min((this.w * 0.84) / (r - l), (this.h * 0.56) / (b - t)),
      0.08,
      1.25,
    );
    this.ty += Math.min(70, this.h * 0.075) / this.tz;
  }
  stop() {
    this.tx = this.x;
    this.ty = this.y;
    this.tz = this.z;
    this.vx = this.vy = this.vz = 0;
    this.anchor = undefined;
  }
  zoom(factor: number, p: Point = { x: this.w / 2, y: this.h / 2 }) {
    this.anchor = p;
    this.tz = clamp(this.tz * factor, 0.08, 4);
    this.vx = this.vy = 0;
  }
  step(dt: number, reduced: boolean) {
    const a = this.anchor,
      before = a && this.world(a);
    for (let time = Math.min(dt, 0.05); time > 0; time -= 0.008) {
      const d = Math.min(time, 0.008);
      this.vx += ((this.tx - this.x) * 260 - this.vx * 28) * d;
      this.vy += ((this.ty - this.y) * 260 - this.vy * 28) * d;
      this.vz += ((this.tz - this.z) * 260 - this.vz * 28) * d;
      this.x += this.vx * d;
      this.y += this.vy * d;
      this.z = clamp(this.z + this.vz * d, 0.08, 4);
    }
    const done =
      reduced ||
      (Math.abs(this.tz - this.z) < 0.0001 &&
        Math.abs(this.vz) < 0.002 &&
        (a !== undefined ||
          Math.hypot(this.tx - this.x, this.ty - this.y, this.vx, this.vy) <
            0.02));
    if (done) {
      this.x = this.tx;
      this.y = this.ty;
      this.z = this.tz;
    }
    if (a && before) {
      this.tx = this.x = before.x - (a.x - this.w / 2) / this.z;
      this.ty = this.y = before.y - (a.y - this.h / 2) / this.z;
    }
    if (done) this.stop();
    return !done;
  }
}
