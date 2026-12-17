import { afterEach, expect, it, vi } from "vitest";
import { SpatialEngine } from "./index";

// Exercise the real channel, model, event bridge and controller without a GPU.
vi.mock("./renderer", () => ({
  Renderer: class {
    destroy() {}
  },
}));

class Socket {
  static OPEN = 1;
  static current: Socket;
  readyState = 1;
  sent: DataView[] = [];
  onopen!: () => void;
  onmessage!: (event: { data: ArrayBuffer }) => void;
  close = vi.fn();
  constructor() {
    Socket.current = this;
  }
  send(frame: DataView) {
    this.sent.push(frame);
  }
  receive(type: number, bytes: number, write: (v: DataView) => void) {
    const v = new DataView(new ArrayBuffer(bytes));
    v.setUint8(0, type);
    v.setUint16(2, 1, true);
    write(v);
    this.onmessage({ data: v.buffer });
  }
  delta(rev: number, change: unknown) {
    const json = new TextEncoder().encode(JSON.stringify(change));
    this.receive(5, 20 + json.length, (v) => {
      v.setBigUint64(4, BigInt(rev), true);
      v.setUint32(16, json.length, true);
      new Uint8Array(v.buffer, 20).set(json);
    });
  }
}

afterEach(() => vi.unstubAllGlobals());

it("joins, maps sparse slots, applies commits, and rolls rejected moves back", () => {
  vi.stubGlobal("WebSocket", Socket);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { setTimeout }));
  vi.stubGlobal("location", { protocol: "https:", host: "auto.test" });
  vi.stubGlobal("requestAnimationFrame", () => 1);
  vi.stubGlobal("cancelAnimationFrame", vi.fn());
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  vi.stubGlobal("matchMedia", () => new EventTarget());
  const canvas = Object.assign(new EventTarget(), {
    clientWidth: 1000,
    clientHeight: 600,
    style: {},
    getAttribute: () => null,
    removeAttribute: vi.fn(),
  }) as unknown as HTMLCanvasElement;
  const box = {
    id: "a",
    name: "node",
    app_id: "fetch_data",
    pos_x: 20,
    pos_y: 60,
    enabled: true,
    config_rev: 7,
  };
  const graph = {
    project: { id: "p", graph_rev: 3 },
    boxes: [box],
    edges: [],
    box_states: {},
    box_slots: { a: 12 },
    edge_slots: {},
  };
  const emit = vi.fn();
  const engine = new SpatialEngine(canvas, graph, emit);
  const ws = Socket.current;
  try {
    ws.onopen();
    expect(ws.sent[0].getBigUint64(4, true)).toBe(3n);
    ws.delta(4, {
      op: "hello_sync",
      ...graph,
      self_peer_id: 3,
      box_slots: { a: 64 },
    });
    engine.select("a");
    const preview = ws.sent.at(-1)!;
    expect(preview.getUint8(0)).toBe(0x82);
    expect(preview.getUint32(6, true)).toBe(64);
    engine.focus("a");
    expect(ws.sent.at(-1)!.getUint32(4, true)).toBe(64);
    ws.receive(1, 32, (v) => {
      v.setUint32(4, 64, true);
      v.setUint8(8, 4);
    });
    expect(emit).toHaveBeenCalledWith(
      "state",
      expect.objectContaining({ id: "a", state: 4 }),
    );
    ws.delta(5, { op: "move_boxes", moves: [{ box_id: "a", x: 240, y: 150 }] });
    expect(emit).toHaveBeenCalledWith(
      "graph",
      expect.objectContaining({
        project: { id: "p", graph_rev: 5 },
        boxes: [{ ...box, pos_x: 240, pos_y: 150 }],
        box_states: { a: expect.objectContaining({ state: 4 }) },
      }),
    );
    engine.space.move("a", { x: 800, y: 700 });
    engine.command({
      op: "move_boxes",
      moves: [{ box_id: "a", x: 800, y: 700 }],
    });
    const request = ws.sent.at(-1)!.getUint32(4, true);
    ws.receive(0x1f, 15, (v) => {
      v.setUint32(4, request, true);
      v.setUint8(8, 1);
      v.setUint16(9, 4, true);
      new Uint8Array(v.buffer, 11).set(new TextEncoder().encode("race"));
    });
    expect(emit).toHaveBeenCalledWith("error", "race");
    expect(engine.space.bounds.get("a")).toMatchObject({ x: 240, y: 150 });
    engine.focus(null);
    expect(ws.sent.at(-1)!.getUint32(4, true)).toBe(0xffffffff);
  } finally {
    engine.destroy();
  }
  expect(ws.close).toHaveBeenCalledTimes(1);

  const history = new SpatialEngine(canvas, graph, emit, true);
  try {
    history.loadSnapshot({ ...graph, boxes: [{ ...box, pos_x: 420 }] });
    history.command({ op: "run_box", box_id: "a" });
    expect(history.space.bounds.get("a")).toMatchObject({ x: 420 });
    expect(emit).toHaveBeenCalledWith("error", "Read-only view");
    expect(Socket.current).toBe(ws);
  } finally {
    history.destroy();
  }
});
