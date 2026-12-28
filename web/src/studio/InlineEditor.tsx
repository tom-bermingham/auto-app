import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { BoxNode, Edge, Inspect } from "../api/types";
import { NODE_W } from "./display";
import type { Camera } from "./camera";
import { toScreen } from "./camera";

function placeEditor(
  cam: Camera,
  box: BoxNode,
  vw: number,
  vh: number,
  panelW: number,
  panelH: number,
): { left: number; top: number } {
  const screen = toScreen(cam, box.pos_x, box.pos_y);
  const gap = 16;
  const right = screen.x + NODE_W * cam.zoom + gap;
  const leftSide = screen.x - panelW - gap;
  let left = right + panelW <= vw - 12 ? right : leftSide >= 12 ? leftSide : Math.max(12, vw - panelW - 12);
  let top = screen.y;
  top = Math.min(Math.max(64, top), Math.max(64, vh - panelH - 12));
  return { left, top };
}

export function InlineEditor({
  projectId,
  box,
  inspect,
  camera,
  viewport,
  readOnly,
  onClose,
  onPatch,
  onRun,
  onDelete,
  onDeleteEdge,
  onConnect,
}: {
  projectId: string;
  box: BoxNode;
  inspect: Inspect;
  camera: Camera;
  viewport: { w: number; h: number };
  readOnly: boolean;
  onClose: () => void;
  onPatch: (body: { name?: string; config?: Record<string, unknown> }) => Promise<void>;
  onRun: () => Promise<void>;
  onDelete: () => Promise<void>;
  onDeleteEdge: (edgeId: string) => Promise<void>;
  onConnect: (body: { src_box_id: string; dst_box_id: string; alias: string; filename: string }) => Promise<void>;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [name, setName] = useState(box.name);
  const [configText, setConfigText] = useState(() => JSON.stringify(box.config ?? {}, null, 2));
  const [pos, setPos] = useState({ left: 0, top: 0 });
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [alias, setAlias] = useState("in");
  const [filename, setFilename] = useState("");
  const [targetId, setTargetId] = useState("");

  useEffect(() => {
    setName(box.name);
    setConfigText(JSON.stringify(box.config ?? {}, null, 2));
    setErr("");
  }, [box.id, box.name, box.config]);

  useLayoutEffect(() => {
    const el = ref.current;
    const h = el?.offsetHeight ?? 360;
    const w = el?.offsetWidth ?? 320;
    setPos(placeEditor(camera, box, viewport.w, viewport.h, w, h));
  }, [camera, box, viewport.w, viewport.h, configText, name]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const edgesIn = inspect.edges.filter((e) => e.dst_box_id === box.id);
  const edgesOut = inspect.edges.filter((e) => e.src_box_id === box.id);
  const others = inspect.boxes.filter((b) => b.id !== box.id);

  const save = async () => {
    setBusy(true);
    setErr("");
    try {
      let config: Record<string, unknown> | undefined;
      try {
        config = JSON.parse(configText) as Record<string, unknown>;
      } catch {
        throw new Error("Config must be valid JSON");
      }
      await onPatch({ name: name.trim() || box.name, config });
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="inline-editor"
      ref={ref}
      style={{ left: pos.left, top: pos.top }}
      onPointerDown={(e) => e.stopPropagation()}
      role="dialog"
      aria-label={`Edit ${box.name}`}
    >
      <h3>{box.app_id}</h3>
      <label>
        Name
        <input
          value={name}
          disabled={readOnly}
          onChange={(e) => setName(e.target.value)}
          onBlur={() => {
            if (!readOnly && name.trim() && name !== box.name) void onPatch({ name: name.trim() });
          }}
        />
      </label>
      <label>
        Config
        <textarea
          value={configText}
          disabled={readOnly}
          onChange={(e) => setConfigText(e.target.value)}
          spellCheck={false}
        />
      </label>
      {!readOnly && (
        <div className="row-actions">
          <button type="button" className="primary" disabled={busy} onClick={() => void save()}>
            Save
          </button>
          <button
            type="button"
            className="primary"
            disabled={busy}
            onClick={() => {
              setBusy(true);
              void onRun().finally(() => setBusy(false));
            }}
          >
            Run
          </button>
          <button
            type="button"
            className="danger"
            disabled={busy}
            onClick={() => {
              if (confirm(`Delete “${box.name}”?`)) void onDelete();
            }}
          >
            Delete
          </button>
        </div>
      )}
      {box.execution?.error && <div className="err">{box.execution.error}</div>}
      <h3 style={{ marginTop: 14 }}>Outputs</h3>
      <div className="outputs">{JSON.stringify(box.outputs ?? {}, null, 2)}</div>
      <h3 style={{ marginTop: 14 }}>Edges</h3>
      <ul className="edge-list">
        {[...edgesIn, ...edgesOut].map((e: Edge) => {
          const inbound = e.dst_box_id === box.id;
          const other = inspect.boxes.find((b) => b.id === (inbound ? e.src_box_id : e.dst_box_id));
          return (
            <li key={e.id}>
              <span>
                {inbound ? "←" : "→"} {other?.name || "?"}{" "}
                <code>
                  {e.alias}
                  {e.filename ? ` · ${e.filename}` : ""}
                </code>
              </span>
              {!readOnly && (
                <button type="button" onClick={() => void onDeleteEdge(e.id)}>
                  Remove
                </button>
              )}
            </li>
          );
        })}
        {!edgesIn.length && !edgesOut.length && <li style={{ color: "var(--mute)" }}>No connections</li>}
      </ul>
      {!readOnly && others.length > 0 && (
        <>
          <h3 style={{ marginTop: 14 }}>Connect out</h3>
          <label>
            Target
            <select value={targetId} onChange={(e) => setTargetId(e.target.value)}>
              <option value="">Select…</option>
              {others.map((b) => (
                <option key={b.id} value={b.id}>
                  {b.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            Alias
            <input value={alias} onChange={(e) => setAlias(e.target.value)} />
          </label>
          <label>
            Filename
            <input value={filename} onChange={(e) => setFilename(e.target.value)} placeholder="optional" />
          </label>
          <div className="row-actions">
            <button
              type="button"
              disabled={!targetId || !alias.trim() || busy}
              onClick={() =>
                void onConnect({
                  src_box_id: box.id,
                  dst_box_id: targetId,
                  alias: alias.trim(),
                  filename: filename.trim(),
                })
              }
            >
              Add edge
            </button>
          </div>
        </>
      )}
      {err && <div className="err">{err}</div>}
      <p style={{ margin: "12px 0 0", fontSize: 11, color: "var(--faint)" }}>
        Project {projectId.slice(0, 8)}…
      </p>
    </div>
  );
}
