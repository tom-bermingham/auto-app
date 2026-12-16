import { describe, it, expect, vi } from "vitest";
import { Camera, Spatial, W, H, type Box, type Graph } from "./spatial";
import { commandFrame, decode, type Sink } from "./protocol";
import { Nodes } from "./buffers";

const graph: Graph = {
  project: { id: "project", graph_rev: 0 },
  boxes: [
    "timer",
    "ai_search",
    "transform_data",
    "publish_files",
    "asset_table",
  ].map((app_id, i) => ({
    app_id,
    id: String(i),
    pos_x: 300 * i,
    pos_y: -100,
    name: app_id,
    config_rev: 1,
    config: {},
    enabled: true,
    fan_in_policy: "fifo",
  })),
  edges: [
    {
      id: "e",
      source_box_id: "1",
      dest_box_id: "2",
      source_port: "out",
      dest_port: "in",
      kind: "data",
      alias: "data",
      enabled: true,
    },
  ],
  box_states: {},
};
describe("spatial editing", () => {
  it("keeps the cache hit bit separate from the app kind", () => {
    const nodes = new Nodes(graph.boxes, {});
    for (let app = 0; app < 8; app++) {
      nodes.state(0, { state: 5, app_flags: app, progress: 0 });
      expect(nodes.u[4] & 2048).toBe(0);
      expect(nodes.f[5]).toBe(0);
      nodes.state(0, { state: 5, app_flags: app | 0x80 });
      expect(nodes.u[4] & 2048).toBe(2048);
    }
  });
  it("rebuilds only incident curve hits when a node moves", () => {
    const s = new Spatial(graph);
    const p = { x: 561, y: -100 + H / 2 };
    expect(s.hit(p, 10)).toEqual({ id: "e", part: "edge" });
    expect(s.hit({ x: 300 + W, y: p.y }, 10).part).toBe("output");
    s.move("1", { x: 300, y: 200 });
    expect(s.hit(p, 10).part).toBe("");
    expect(s.hit({ x: p.x, y: p.y + 150 }, 10)).toEqual({
      id: "e",
      part: "edge",
    });
    s.move("1", { x: -400, y: 200 });
    expect(s.query({ x: -425, y: 190, w: 70, h: 100 })).toEqual(["1"]);
    expect(s.hit({ x: 310, y: -90 }, 8).id).toBe("");
  });
  it("rejects cycles and incompatible ports before sending a command", () => {
    const s = new Spatial(graph);
    expect(s.link("2", "1")).toMatch(/cycle/);
    expect(s.link("2", "2")).toMatch(/cycle/);
    expect(s.link("1", "4")).toMatch(/Trigger/);
    expect(s.link("0", "2")).toMatch(/Data/);
    expect(s.link("0", "1")).toMatchObject({
      kind: "trigger",
      source_port: "tick",
      dest_port: "trigger",
    });
    expect(s.link("3", "2")).toMatchObject({
      kind: "data",
      source_port: "manifest",
      dest_port: "in",
    });
  });
  it("keeps the pointer fixed at all spring steps and clamps zoom", () => {
    const c = new Camera();
    c.w = 1400;
    c.h = 800;
    const p = { x: 280, y: 557 },
      world = c.world(p);
    for (const factor of [20, 0.0001]) {
      c.zoom(factor, p);
      for (let i = 0; i < 160; i++) {
        c.step(1 / 120, false);
        expect(c.world(p).x).toBeCloseTo(world.x, 7);
        expect(c.world(p).y).toBeCloseTo(world.y, 7);
      }
      expect(c.z).toBe(factor > 1 ? 4 : 0.08);
    }
  });
  it("packs 48 byte nodes, preserving app and selection during telemetry", () => {
    const nodes = new Nodes(graph.boxes, graph.box_states);
    expect(nodes.f.byteLength).toBe(48 * graph.boxes.length);
    nodes.u[16] |= 256;
    nodes.state(1, { state: 4, progress: 0.25, gen_seq: 88, file_count: 3 });
    expect(nodes.u[16]).toBe(256 + 32 + 4);
    expect(nodes.f[17]).toBe(0.25);
    expect(nodes.u[21]).toBe((3 << 16) + 88);
  });
  it("indexes a 2,000-node, 4,000-edge graph including negative positions", () => {
    const boxes: Box[] = Array.from({ length: 2000 }, (_, i) => ({
      ...graph.boxes[1],
      id: String(i),
      pos_x: (i % 50) * 300 - 7500,
      pos_y: Math.floor(i / 50) * 170,
    }));
    const edges = Array.from({ length: 4000 }, (_, i) => ({
      ...graph.edges[0],
      id: String(i),
      source_box_id: String(i % 1949),
      dest_box_id: String((i % 1949) + (i < 2000 ? 1 : 50)),
    }));
    const s = new Spatial({ ...graph, boxes, edges });
    expect(s.curves.size).toBe(4000);
    expect(s.hit({ x: -7450, y: 25 }, 10).id).toBe("0");
  });
});

describe("binary telemetry", () => {
  it("encodes long UTF-8 command payloads with a u32 length", () => {
    const cmd = { op: "update_config", config: "界".repeat(30000) };
    const v = commandFrame(777, cmd);
    expect(v.getUint32(0, true)).toBe(0x83);
    expect(v.getUint32(4, true)).toBe(777);
    expect(v.getUint32(8, true)).toBe(v.byteLength - 12);
    expect(
      JSON.parse(new TextDecoder().decode(new Uint8Array(v.buffer, 12))),
    ).toEqual(cmd);
  });
  it("dispatches sparse 28 byte state records and rejects truncated batches", () => {
    const state = vi.fn(),
      sink = { state } as unknown as Sink;
    const v = new DataView(new ArrayBuffer(60));
    v.setUint8(0, 1);
    v.setUint16(2, 2, true);
    v.setUint32(4, 1200, true);
    v.setUint32(32, 500000, true);
    decode(v.buffer, sink);
    expect(state.mock.calls.map(([id, , p]) => [id, p])).toEqual([
      [1200, 4],
      [500000, 32],
    ]);
    expect(() => decode(v.buffer.slice(0, 55), sink)).toThrow();
    expect(state).toHaveBeenCalledTimes(2);
  });
  it("reads graph revisions and host throughput beyond 32 bits", () => {
    const delta = vi.fn(),
      emit = vi.fn(),
      sink = { delta, emit } as unknown as Sink;
    const v = new DataView(new ArrayBuffer(28));
    v.setUint8(0, 5);
    v.setBigUint64(4, 2n ** 37n, true);
    v.setUint32(12, 5, true);
    v.setUint32(16, 2, true);
    new Uint8Array(v.buffer, 20).set([123, 125]);
    decode(v.buffer, sink);
    expect(delta).toHaveBeenCalledWith(2 ** 37, 5, {});
    v.setUint8(0, 4);
    v.setBigUint64(20, 2n ** 36n, true);
    decode(v.buffer, sink);
    expect(emit).toHaveBeenCalledWith(
      "telemetry",
      expect.objectContaining({ bytes_per_sec: 2 ** 36 }),
    );
  });
  it("decodes preview and stream payloads without ASCII assumptions", () => {
    const preview = vi.fn(),
      stream = vi.fn(),
      sink = { preview, stream } as unknown as Sink;
    const v = new DataView(new ArrayBuffer(20));
    v.setUint8(0, 0x12);
    v.setUint16(4, 33, true);
    v.setUint8(6, 2);
    v.setUint8(7, 1);
    v.setUint32(8, 9, true);
    v.setFloat32(12, -4.25, true);
    v.setFloat32(16, 7.75, true);
    decode(v.buffer, sink);
    expect(preview).toHaveBeenCalledWith(33, 2, [
      { slot: 9, x: -4.25, y: 7.75 },
    ]);
    const bytes = new TextEncoder().encode("μs");
    v.setUint8(0, 3);
    v.setUint32(4, 800, true);
    v.setUint8(8, 1);
    v.setUint16(10, bytes.length, true);
    new Uint8Array(v.buffer, 12).set(bytes);
    decode(v.buffer, sink);
    expect(stream).toHaveBeenCalledWith(800, 1, "μs");
  });
});
