import {
  Channel,
  commandFrame,
  type Emit,
  type PeerInfo,
  type Preview,
} from "./protocol";
import { Camera, Spatial, position, type Graph, type Point } from "./spatial";
import { Interaction, Nodes, PulseRing, type Remote } from "./buffers";
import { Controller } from "./controller";
import { Renderer } from "./renderer";

type Snapshot = Graph & {
  box_slots: Record<string, number>;
  edge_slots: Record<string, number>;
};
type Pending = { cmd: any; timer: number };

/** Spatial canvas and its single project channel. No HUD state is needed to draw. */
export class SpatialEngine {
  readonly canvas: HTMLCanvasElement;
  readonly camera = new Camera();
  readonly ui = new Interaction();
  readonly emit: Emit;
  space!: Spatial;
  private graph!: Snapshot;
  private nodes!: Nodes;
  private readonly pulses = new PulseRing();
  private readonly peers = new Map<number, Remote>();
  private readonly channel: Channel;
  private readonly controller: Controller;
  private readonly observer: ResizeObserver;
  private readonly events = new AbortController();
  private readonly motion = matchMedia("(prefers-reduced-motion: reduce)");
  private readonly pending = new Map<number, Pending>();
  private readonly boxIndex = new Map<string, number>();
  private slotToIndex: number[] = [];
  private slotToEdge: string[] = [];
  private self = 0;
  private sequence = 0;
  private focused: string | null = null;
  private renderer: Renderer;
  private frame = 0;
  private tick = 0;
  private last = 0;
  private lost = false;
  private disposed = false;

  constructor(
    canvas: HTMLCanvasElement,
    graph: any,
    onEvent: (type: string, data: any) => void,
    readonly historical = false,
    readonly locked = historical,
  ) {
    this.canvas = canvas;
    this.emit = onEvent;
    this.replace({
      ...graph,
      box_states: { ...graph.box_states },
      box_slots: { ...graph.box_slots },
      edge_slots: { ...graph.edge_slots },
    });
    this.renderer = new Renderer(canvas);
    this.resize();
    this.camera.fit(this.space.bounds.values());
    this.camera.step(0, true);
    this.controller = new Controller(this);
    this.observer = new ResizeObserver(this.resize);
    this.observer.observe(canvas);
    const options = { signal: this.events.signal };
    this.motion.addEventListener("change", this.dirty, options);
    window.addEventListener("resize", this.resize, options);
    canvas.addEventListener(
      "webglcontextlost",
      (e) => {
        e.preventDefault();
        this.lost = true;
        cancelAnimationFrame(this.frame);
        this.frame = 0;
      },
      options,
    );
    canvas.addEventListener(
      "webglcontextrestored",
      () => {
        this.renderer = new Renderer(canvas);
        this.nodes.lo = 0;
        this.nodes.hi = this.graph.boxes.length;
        this.lost = false;
        this.dirty();
      },
      options,
    );
    this.channel = new Channel(
      graph.project.id,
      {
        emit: (type, data) => {
          if (type === "connected" && !data) {
            this.controller.cancel();
            this.roster([]);
            this.self = 0;
            for (const [req] of this.pending)
              this.ack(
                req,
                1,
                "Disconnected before acknowledgment; reconnecting to sync changes",
              );
          }
          this.emit(type, data);
        },
        delta: (rev, actor, change) => this.delta(rev, actor, change),
        roster: (list) => this.roster(list),
        cursor: (id, _tool, x, y) => {
          const peer = this.peers.get(id);
          if (
            !peer ||
            !Number.isFinite(x) ||
            !Number.isFinite(y) ||
            (!peer.target && x === 0 && y === 0)
          )
            return;
          if (peer.target?.x === x && peer.target.y === y) return;
          peer.target = { x, y };
          peer.pos ??= { x, y };
          this.dirty();
        },
        preview: (id, kind, items) => {
          const peer = this.peers.get(id);
          if (!peer || kind > 2) return;
          peer.kind = kind;
          peer.items = items.flatMap((item) => {
            const slot = this.slotToIndex[item.slot];
            return slot === undefined ? [] : [{ ...item, slot }];
          });
          this.dirty();
        },
        state: (slot, v, p) => this.state(slot, v, p),
        pulse: (slot, kind, value) => {
          const id = this.slotToEdge[slot];
          if (id && Number.isFinite(value) && !this.motion.matches) {
            this.pulses.push(id, kind, value);
            this.dirty();
          }
        },
        stream: (slot, kind, text) => {
          const id = this.graph.boxes[this.slotToIndex[slot]]?.id;
          if (id && id === this.focused)
            this.emit("stream", { id, kind, text });
        },
        ack: (req, status, detail) => this.ack(req, status, detail),
      },
      historical,
    );
    this.channel.revision = graph.project.graph_rev;
  }

  readonly readings = new Map<string, string>();
  private replace(g: Snapshot) {
    const old = this.graph;
    this.graph = g;
    this.space = new Spatial(g);
    this.nodes = new Nodes(g.boxes, g.box_states);
    this.slotToIndex = [];
    this.slotToEdge = [];
    this.boxIndex.clear();
    g.boxes.forEach((b, i) => {
      this.boxIndex.set(b.id, i);
      this.slotToIndex[(g.box_slots[b.id] ??= i)] = i;
    });
    g.edges.forEach(
      (e, i) => (this.slotToEdge[(g.edge_slots[e.id] ??= i)] = e.id),
    );
    for (const peer of this.peers.values()) {
      peer.items = peer.items.flatMap((item) => {
        const slot = this.boxIndex.get(old.boxes[item.slot]?.id);
        return slot === undefined ? [] : [{ ...item, slot }];
      });
    }
    if (!this.space.edges.has(this.ui.edge)) this.ui.edge = "";
    for (const id of this.ui.selected)
      if (!this.space.boxes.has(id)) {
        this.ui.selected.delete(id);
        this.emit("select", [...this.ui.selected].at(-1) ?? null);
      }
    if (this.focused && !this.space.boxes.has(this.focused)) this.focus(null);
  }

  private delta(rev: number, actor: number, d: any) {
    const g = this.graph;
    if (d.op === "hello_sync") {
      this.self = d.self_peer_id;
      this.peers.delete(this.self);
      this.replace({
        project: d.project ?? g.project,
        boxes: d.boxes ?? g.boxes,
        edges: d.edges ?? g.edges,
        box_slots: d.box_slots,
        edge_slots: d.edge_slots,
        box_states: { ...g.box_states, ...d.box_states },
      });
      if (this.focused) this.focus(this.focused);
      this.presence();
    } else {
      if (rev <= g.project.graph_rev) return;
      if (d.op === "move_boxes") {
        const boxes = g.boxes.slice();
        for (const m of d.moves) {
          const i = this.boxIndex.get(m.box_id);
          if (i === undefined) continue;
          const b = (boxes[i] = { ...boxes[i], pos_x: m.x, pos_y: m.y });
          this.space.boxes.set(b.id, b);
          this.space.move(b.id, position(b));
        }
        this.graph = { ...g, boxes };
      } else {
        let boxes = g.boxes,
          edges = g.edges;
        const box_slots = { ...g.box_slots },
          edge_slots = { ...g.edge_slots, ...d.edge_slots },
          box_states = { ...g.box_states };
        if (d.box) {
          boxes = this.boxIndex.has(d.box.id)
            ? boxes.map((b) => (b.id === d.box.id ? d.box : b))
            : [...boxes, d.box];
          box_slots[d.box.id] = d.box_slot ?? d.slot ?? box_slots[d.box.id];
          box_states[d.box.id] ??= {
            state: 0,
            progress: 0,
            gen_seq: 0,
            file_count: 0,
            last_duration_us: 0,
            cost_microusd: 0,
          };
          if (d.edges) edges = [...edges, ...d.edges];
        } else if (d.edge) {
          edges = this.space.edges.has(d.edge.id)
            ? edges.map((e) => (e.id === d.edge.id ? d.edge : e))
            : [...edges, d.edge];
          edge_slots[d.edge.id] =
            d.edge_slot ?? d.slot ?? edge_slots[d.edge.id];
        } else if (d.op === "delete_box") {
          if (this.ui.selected.has(d.box_id) || this.ui.wire?.id === d.box_id)
            this.controller.cancel();
          boxes = boxes.filter((b) => b.id !== d.box_id);
          edges = edges.filter(
            (e) => e.source_box_id !== d.box_id && e.dest_box_id !== d.box_id,
          );
          delete box_states[d.box_id];
        } else if (d.op === "delete_edge")
          edges = edges.filter((e) => e.id !== d.edge_id);
        const preview = this.controller.dragging
          ? new Map(this.space.bounds)
          : undefined;
        this.replace({ ...g, boxes, edges, box_slots, edge_slots, box_states });
        if (preview)
          for (const id of this.ui.selected)
            if (preview.has(id)) this.space.move(id, preview.get(id)!);
      }
      const peer = this.peers.get(actor);
      if (peer && peer.kind !== 0) peer.items = [];
    }
    this.graph.project = { ...this.graph.project, graph_rev: rev };
    this.channel.revision = rev;
    this.emitGraph();
    this.dirty();
  }
  private emitGraph() {
    this.emit("graph", {
      ...this.graph,
      box_states: { ...this.graph.box_states },
    });
  }
  private state(slot: number, v: DataView, p: number) {
    const i = this.slotToIndex[slot],
      b = this.graph.boxes[i];
    if (!b) return;
    const old = this.graph.box_states[b.id];
    const s = {
      ...old,
      state: v.getUint8(p + 4),
      app_flags: v.getUint8(p + 5),
      progress: v.getFloat32(p + 8, true),
      gen_seq: v.getUint32(p + 12, true),
      file_count: v.getUint32(p + 16, true),
      last_duration_us: v.getUint32(p + 20, true),
      cost_microusd: v.getUint32(p + 24, true),
    };
    if (s.state !== old?.state || s.gen_seq !== old?.gen_seq)
      this.readings.delete(b.id);
    if (s.state !== 3) s.pending_hitl = 0;
    if (s.state === 0 || s.state >= 5) s.active_execution_id = null;
    this.graph.box_states[b.id] = s;
    this.nodes.state(i, s);
    this.dirty();
    if (
      !old ||
      old.state !== s.state ||
      old.progress !== s.progress ||
      old.gen_seq !== s.gen_seq ||
      old.file_count !== s.file_count ||
      old.last_duration_us !== s.last_duration_us ||
      old.cost_microusd !== s.cost_microusd ||
      (old.app_flags ?? 0) !== s.app_flags
    )
      this.emit("state", { id: b.id, ...s });
  }
  private roster(list: PeerInfo[]) {
    const ids = new Set(list.map((p) => p.peer_id));
    this.peers.forEach((_, id) => {
      if (!ids.has(id)) this.peers.delete(id);
    });
    for (const p of list)
      if (p.peer_id !== this.self) {
        const existing = this.peers.get(p.peer_id);
        if (existing) Object.assign(existing, p);
        else this.peers.set(p.peer_id, { ...p, kind: 0, items: [] });
      }
    this.emit("peers", list);
    this.dirty();
  }
  presence(p?: Point) {
    if (!this.self) return;
    const wire = this.ui.wire;
    const kind = wire ? 2 : this.controller.dragging ? 1 : 0;
    if (p) this.channel.cursor(kind, p.x, p.y);
    if (p && !kind) return;
    const items: Preview[] = [];
    if (wire)
      items.push({ slot: this.graph.box_slots[wire.id], ...wire.target });
    else
      for (const id of this.ui.selected) {
        const b = this.space.bounds.get(id);
        if (b) items.push({ slot: this.graph.box_slots[id], x: b.x, y: b.y });
      }
    this.channel.preview(kind, items);
  }
  private ack(req: number, status: number, detail: string) {
    const pending = this.pending.get(req);
    if (!pending) return;
    clearTimeout(pending.timer);
    this.pending.delete(req);
    const cmd = pending.cmd;
    if (status) {
      if (cmd.op === "move_boxes")
        for (const m of cmd.moves) {
          const b = this.space.boxes.get(m.box_id);
          if (b) this.space.move(b.id, position(b));
        }
      this.emit("error", detail);
    } else if (
      ["create_box", "add_box"].includes(cmd.op) &&
      this.space.boxes.has(detail)
    )
      this.select(detail);
    this.dirty();
  }
  command(cmd: any) {
    if (this.disposed) return;
    if (this.locked) return this.emit("error", "Read-only view");
    const box = this.space.boxes.get(cmd.box_id);
    if (box && cmd.expected_config_rev == null)
      cmd = { ...cmd, expected_config_rev: box.config_rev };
    const req = ++this.sequence;
    const timer = window.setTimeout(
      () => this.ack(req, 1, "Command acknowledgment timed out"),
      30000,
    );
    this.pending.set(req, { cmd, timer });
    const frame = commandFrame(req, cmd);
    if (frame.byteLength > 1024 * 1024)
      this.ack(req, 1, "Command exceeds 1 MiB");
    else if (!this.channel.send(frame))
      this.ack(req, 1, "Project is disconnected");
  }
  loadSnapshot(g: any) {
    if (!this.historical) throw Error("Not a history viewer");
    this.controller.cancel();
    this.readings.clear();
    this.replace({ ...g, box_slots: {}, edge_slots: {} });
    this.dirty();
  }
  syncLive(g: any) {
    this.controller.cancel();
    this.readings.clear();
    this.replace({
      ...g,
      box_slots: g.box_slots ?? this.graph.box_slots,
      edge_slots: g.edge_slots ?? this.graph.edge_slots,
    });
    if (g.project?.graph_rev != null) {
      this.channel.revision = g.project.graph_rev;
    }
    this.dirty();
  }
  run(id: string) {
    if (this.locked) return this.select(id);

    if (this.space.boxes.get(id)?.app_id === "input_form") {
      this.select(id);
      this.emit("open", id);
    } else this.command({ op: "run_box", box_id: id });
  }
  focus(id: string | null) {
    this.focused = id;
    this.channel.focus(id ? (this.graph.box_slots[id] ?? -1) : -1);
  }
  select(id: string | null) {
    this.controller.select(id && this.space.boxes.has(id) ? id : null);
  }
  fit() {
    this.camera.fit(this.space.bounds.values());
    this.dirty();
  }
  zoom(factor: number) {
    if (Number.isFinite(factor) && factor > 0) {
      this.camera.zoom(factor);
      this.dirty();
    }
  }
  center() {
    return { x: this.camera.x, y: this.camera.y };
  }
  private resize = () => {
    const { canvas, camera } = this;
    const dpr = window.devicePixelRatio || 1;
    camera.w = Math.max(canvas.clientWidth, 1);
    camera.h = Math.max(canvas.clientHeight, 1);
    const w = Math.round(camera.w * dpr),
      h = Math.round(camera.h * dpr);
    if (canvas.width !== w) canvas.width = w;
    if (canvas.height !== h) canvas.height = h;
    this.dirty();
  };
  dirty = () => {
    if (!this.frame && !this.disposed && !this.lost)
      this.frame = requestAnimationFrame(this.draw);
  };
  private draw = (now: number) => {
    this.frame = 0;
    clearTimeout(this.tick);
    const dt = Math.max(0.001, Math.min(0.05, (now - this.last) / 1000));
    this.last = now;
    const reduced = this.motion.matches;
    let moving = this.camera.step(dt, reduced);
    for (const peer of this.peers.values()) {
      const p = peer.pos,
        t = peer.target;
      if (!p || !t) continue;
      if (reduced || Math.hypot(t.x - p.x, t.y - p.y) < 0.05)
        Object.assign(p, t);
      else {
        const a = 1 - Math.exp(-dt * 32);
        p.x += (t.x - p.x) * a;
        p.y += (t.y - p.y) * a;
        moving = true;
      }
    }
    if (this.graph.boxes.length <= 80)
      this.canvas.dispatchEvent(new Event("worldchange"));
    const result = this.renderer.render(
      this.camera,
      this.graph,
      this.space,
      this.ui,
      this.nodes,
      this.pulses,
      this.peers.values(),
      now,
      reduced,
      this.locked,
      this.readings,
    );
    if (moving || result.animated) this.dirty();
    else if (result.ticking)
      this.tick = window.setTimeout(this.dirty, 1000 - (Date.now() % 1000));
  };
  destroy() {
    if (this.disposed) return;
    this.disposed = true;
    this.events.abort();
    this.observer.disconnect();
    cancelAnimationFrame(this.frame);
    clearTimeout(this.tick);
    for (const p of this.pending.values()) clearTimeout(p.timer);
    this.pending.clear();
    this.channel.destroy();
    this.controller.destroy();
    this.renderer.destroy();
  }
}
