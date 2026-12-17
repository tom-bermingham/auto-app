// Little-endian spec frames; a full hello_sync precedes telemetry on each join.
const encoder = new TextEncoder();
const decoder = new TextDecoder();
export type PeerInfo = { peer_id: number; color_idx: number; handle: string };
export type Preview = { slot: number; x: number; y: number };
export type Emit = (type: string, data: any) => void;

export interface Sink {
  state(slot: number, view: DataView, offset: number): void;
  pulse(slot: number, kind: number, intensity: number): void;
  stream(slot: number, kind: number, text: string): void;
  delta(rev: number, actor: number, change: any): void;
  roster(peers: PeerInfo[]): void;
  cursor(id: number, tool: number, x: number, y: number): void;
  preview(id: number, kind: number, items: Preview[]): void;
  ack(request: number, status: number, detail: string): void;
  emit: Emit;
}

export function decode(data: ArrayBuffer, sink: Sink) {
  const view = new DataView(data);
  const u8 = (i: number) => view.getUint8(i);
  const u16 = (i: number) => view.getUint16(i, true);
  const u32 = (i: number) => view.getUint32(i, true);
  const u64 = (i: number) => u32(i) + 4294967296 * u32(i + 4);
  const float = (i: number) => view.getFloat32(i, true);
  const text = (i: number, len: number) =>
    decoder.decode(new Uint8Array(data, i, len));
  const count = u16(2);
  let p = 4;
  switch (u8(0)) {
    case 1:
      if (data.byteLength < 4 + count * 28) throw Error("Incomplete states");
      for (let i = 0; i < count; i++, p += 28) sink.state(u32(p), view, p);
      break;
    case 2:
      for (let i = 0; i < count; i++, p += 12)
        sink.pulse(u32(p), u8(p + 4), float(p + 8));
      break;
    case 3:
      sink.stream(u32(4), u8(8), text(12, u16(10)));
      break;
    case 4:
      sink.emit("telemetry", {
        dispatch_p95_us: u32(4),
        active_workers: u16(8),
        queue_depth: u16(10),
        wal_kb: u32(12),
        rss_mb: u32(16),
        bytes_per_sec: u64(20),
      });
      break;
    case 5:
      sink.delta(u64(4), u32(12), JSON.parse(text(20, u32(16))));
      break;
    case 0x10: {
      const peers: PeerInfo[] = [];
      for (let i = 0; i < count; i++) {
        const length = u8(p + 3);
        peers.push({
          peer_id: u16(p),
          color_idx: u8(p + 2),
          handle: text(p + 4, length),
        });
        p += 4 + length;
      }
      sink.roster(peers);
      break;
    }
    case 0x11:
      for (let i = 0; i < count; i++, p += 12)
        sink.cursor(u16(p), u8(p + 2), float(p + 4), float(p + 8));
      break;
    case 0x12: {
      // The room relays the action payload verbatim. Use slot + xy triples
      // for all three actions so a single packet replaces a peer's preview.
      const items: Preview[] = [];
      for (let i = 0; i < u8(7); i++) {
        const j = 8 + i * 12,
          x = float(j + 4),
          y = float(j + 8);
        if (Number.isFinite(x) && Number.isFinite(y))
          items.push({ slot: u32(j), x, y });
      }
      sink.preview(u16(4), u8(6), items);
      break;
    }
    case 0x1f:
      sink.ack(u32(4), u8(8), text(11, u16(9)));
      break;
  }
}

function frame(op: number, size: number) {
  const v = new DataView(new ArrayBuffer(size));
  v.setUint8(0, op);
  return v;
}
export function commandFrame(req: number, cmd: any) {
  const bytes = encoder.encode(JSON.stringify(cmd));
  const v = frame(0x83, 12 + bytes.length);
  v.setUint32(4, req, true);
  v.setUint32(8, bytes.length, true);
  new Uint8Array(v.buffer, 12).set(bytes);
  return v;
}

export class Channel {
  private ws?: WebSocket;
  private timer = 0;
  private retries = 0;
  revision = 0;
  private url: string;
  private sink: Sink;

  constructor(project: string, sink: Sink, readOnly = false) {
    this.sink = sink;
    this.url = `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws/projects/${encodeURIComponent(project)}`;
    if (!readOnly) this.connect();
  }
  private connect() {
    const ws = (this.ws = new WebSocket(this.url));
    ws.binaryType = "arraybuffer";
    ws.onopen = () => {
      this.retries = 0;
      const hello = frame(0x80, 20);
      hello.setBigUint64(4, BigInt(this.revision), true);
      ws.send(hello);
      this.sink.emit("connected", true);
    };
    ws.onmessage = (event) => {
      try {
        decode(event.data, this.sink);
      } catch (e) {
        this.sink.emit("error", `WebSocket: ${e}`);
      }
    };
    ws.onclose = () => {
      this.timer = window.setTimeout(
        () => this.connect(),
        Math.min(15000, 500 * 2 ** this.retries++),
      );
      this.sink.emit("connected", false);
    };
  }
  send(v: DataView, ephemeral = false) {
    if (
      this.ws?.readyState !== WebSocket.OPEN ||
      (ephemeral && this.ws.bufferedAmount > 65536)
    )
      return false;
    this.ws.send(v);
    return true;
  }
  focus(slot: number) {
    const v = frame(0x84, 8);
    v.setUint32(4, slot, true);
    this.send(v);
  }
  cursor(tool: number, x: number, y: number) {
    const v = frame(0x81, 14);
    v.setUint8(4, tool);
    v.setFloat32(6, x, true);
    v.setFloat32(10, y, true);
    this.send(v, true);
  }
  preview(kind: number, items: Preview[]) {
    const n = Math.min(255, items.length),
      v = frame(0x82, 6 + 12 * n);
    v.setUint16(2, 1, true);
    v.setUint8(4, kind);
    v.setUint8(5, n);
    for (let i = 0; i < n; i++) {
      const p = 6 + i * 12;
      v.setUint32(p, items[i].slot, true);
      v.setFloat32(p + 4, items[i].x, true);
      v.setFloat32(p + 8, items[i].y, true);
    }
    this.send(v, kind !== 0);
  }
  destroy() {
    clearTimeout(this.timer);
    if (this.ws) {
      this.ws.onclose = this.ws.onopen = this.ws.onmessage = null;
      this.ws.close();
      this.ws = undefined;
    }
  }
}
