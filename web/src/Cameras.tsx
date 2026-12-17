import { useEffect, useRef, useState } from "react";
import { Users, X } from "lucide-react";
import type { SpatialEngine } from "./engine";
type Pose = { x: number; y: number; z: number };
type Peer = {
  peer: string;
  username: string;
  camera: Pose;
  selection?: string;
};
function pose({ x, y, z }: Pose): Pose {
  return { x, y, z };
}
function valid(camera: Pose) {
  return (
    camera &&
    [camera.x, camera.y, camera.z].every(Number.isFinite) &&
    camera.z >= 0.08 &&
    camera.z <= 4
  );
}
// World-space camera sharing is voluntary. Starting a follow keeps the private
// camera locally until the viewer leaves, the presenter leaves, or a disconnect.
export function Cameras({
  pid,
  engine,
  seq,
  count,
}: {
  pid: string;
  engine: SpatialEngine;
  seq: number;
  count: number;
}) {
  const [menu, open] = useState(false),
    [sharing, share] = useState(false),
    [following, follow] = useState(""),
    [guests, list] = useState<Peer[]>([]);
  const socket = useRef<WebSocket | null>(null),
    positions = useRef(new Map<string, Peer>()),
    target = useRef(""),
    last = useRef(seq);
  useEffect(() => {
    let live = true,
      timer = 0;
    const connect = () => {
      const ws = new WebSocket(
        (location.protocol === "https:" ? "wss://" : "ws://") +
          location.host +
          "/ws/v2/projects/" +
          pid +
          "?after=" +
          (last.current || 0),
      );
      socket.current = ws;
      ws.onmessage = (e) => {
        if (!live) return;
        const v = JSON.parse(e.data);
        if (Number.isSafeInteger(v.seq)) last.current = v.seq;
        if (v.type === "presence" && valid(v.camera)) {
          const old = positions.current.get(v.peer);
          positions.current.set(v.peer, v);
          if (!old || old.selection !== v.selection)
            list([...positions.current.values()]);
          if (target.current === v.peer) {
            const c = engine.camera;
            c.tx = v.camera.x;
            c.ty = v.camera.y;
            c.tz = v.camera.z;
            engine.dirty();
          }
        } else if (v.type === "leave") {
          positions.current.delete(v.peer);
          if (v.peer === target.current) follow("");
          list([...positions.current.values()]);
        }
      };
      ws.onclose = () => {
        if (!live) return;
        positions.current.clear();
        list([]);
        follow("");
        timer = window.setTimeout(connect, 2000);
      };
    };
    connect();
    return () => {
      live = false;
      window.clearTimeout(timer);
      socket.current?.close();
    };
  }, [pid, engine]);
  useEffect(() => {
    if (!sharing) return;
    let last = "",
      heartbeat = 0;
    const timer = window.setInterval(() => {
      const ws = socket.current;
      if (!ws || ws.readyState !== 1 || ws.bufferedAmount > 8192) return;
      const camera = pose(engine.camera);
      const msg = JSON.stringify({
        type: "presence",
        ...camera,
        camera,
        selection: [...engine.ui.selected].at(-1) || null,
      });
      if (msg === last && performance.now() - heartbeat < 1300) return;
      ws.send(msg);
      last = msg;
      heartbeat = performance.now();
    }, 80);
    return () => {
      clearInterval(timer);
      if (socket.current?.readyState === 1)
        socket.current.send('{"type":"leave"}');
    };
  }, [sharing, engine]);
  useEffect(() => {
    const c = engine.camera;
    const who = positions.current.get(following);
    if (!who) return;
    const saved = pose(c);
    target.current = following;
    c.stop();
    c.tx = who.camera.x;
    c.ty = who.camera.y;
    c.tz = who.camera.z;
    engine.dirty();
    return () => {
      target.current = "";
      Object.assign(c, saved);
      c.stop();
      engine.dirty();
    };
  }, [following, engine]);
  return (
    <>
      <button title="Collaborators" onClick={() => open(!menu)}>
        <Users size={16} />
        {following ? "Following" : sharing ? "Sharing" : count}
      </button>
      {menu && (
        <aside className="panel collaborators">
          <header>
            <h2>Camera</h2>
            <button onClick={() => open(false)}>
              <X size={16} />
            </button>
          </header>
          {following ? (
            <button onClick={() => follow("")}>Return to my view</button>
          ) : (
            <button onClick={() => share(!sharing)}>
              {sharing ? "Stop sharing" : "Share my view"}
            </button>
          )}
          {!sharing &&
            !following &&
            (guests.length ? (
              guests.map((g) => (
                <button
                  className="row"
                  onClick={() => {
                    follow(g.peer);
                    open(false);
                  }}
                  key={g.peer}
                >
                  Follow {g.username}{" "}
                  {g.selection && engine.space.boxes.has(g.selection)
                    ? " · " + engine.space.boxes.get(g.selection)?.name
                    : ""}
                </button>
              ))
            ) : (
              <p>
                Available cameras appear here when collaborators share their
                view.
              </p>
            ))}
        </aside>
      )}
    </>
  );
}
