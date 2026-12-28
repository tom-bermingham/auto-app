import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, openProjectEvents } from "../api/client";
import type { HistoryEvent, Inspect, ProjectSummary } from "../api/types";
import { APP_CATALOG } from "../api/types";
import {
  type Camera,
  fitCamera,
  panBy,
  toScreen,
  toWorld,
  wheelZoomFactor,
  zoomAt,
} from "./camera";
import {
  NODE_H,
  NODE_W,
  appLabel,
  cursorSeq,
  execTone,
  formatSeq,
  primaryReading,
  publicationLines,
} from "./display";
import { Assistant } from "./Assistant";
import { InlineEditor } from "./InlineEditor";
import { Brand, ProjectSwitcher } from "./ProjectBar";
import { TimeRuler } from "./TimeRuler";

const SHEET_W = 320;

function edgePath(
  x1: number,
  y1: number,
  x2: number,
  y2: number,
): string {
  const dx = Math.max(40, Math.abs(x2 - x1) * 0.45);
  return `M ${x1} ${y1} C ${x1 + dx} ${y1}, ${x2 - dx} ${y2}, ${x2} ${y2}`;
}

/** Nudge camera so a world-space box stays inside the visible stage. */
function keepBoxInView(
  cam: Camera,
  box: { pos_x: number; pos_y: number },
  vw: number,
  vh: number,
  pad = 48,
): Camera {
  const tl = toScreen(cam, box.pos_x, box.pos_y);
  const br = toScreen(cam, box.pos_x + NODE_W, box.pos_y + NODE_H);
  let dx = 0;
  let dy = 0;
  if (tl.x < pad) dx = pad - tl.x;
  else if (br.x > vw - pad) dx = vw - pad - br.x;
  if (tl.y < pad) dy = pad - tl.y;
  else if (br.y > vh - pad) dy = vh - pad - br.y;
  if (!dx && !dy) return cam;
  return panBy(cam, dx, dy);
}

function notice(message: string) {
  window.dispatchEvent(new CustomEvent("notice", { detail: message }));
}

export default function Studio() {
  const stageRef = useRef<HTMLDivElement>(null);
  const [projects, setProjects] = useState<ProjectSummary[]>([]);
  const [projectId, setProjectId] = useState("");
  const [inspect, setInspect] = useState<Inspect | null>(null);
  const [history, setHistory] = useState<HistoryEvent[]>([]);
  const [liveCursor, setLiveCursor] = useState("main@0");
  const [scrubCursor, setScrubCursor] = useState<string | null>(null);
  const [selected, setSelected] = useState("");
  const [camera, setCamera] = useState<Camera>({ x: 0, y: 0, zoom: 1 });
  const [viewport, setViewport] = useState({ w: 1440, h: 900 });
  const [panning, setPanning] = useState(false);
  const [assistantOpen, setAssistantOpen] = useState(false);
  const [addMenu, setAddMenu] = useState<{ x: number; y: number; wx: number; wy: number } | null>(null);
  const [fittedFor, setFittedFor] = useState("");
  const drag = useRef<{
    mode: "pan" | "box";
    id?: string;
    ox: number;
    oy: number;
    startX: number;
    startY: number;
    moved: boolean;
  } | null>(null);
  const spaceDown = useRef(false);
  const liveInspect = useRef<Inspect | null>(null);

  const isScrubbing = scrubCursor !== null;
  const viewCursor = scrubCursor || liveCursor;

  const refreshProjects = useCallback(async () => {
    const list = await api.projects();
    setProjects(list);
    return list;
  }, []);

  const scrubRef = useRef<string | null>(null);
  scrubRef.current = scrubCursor;

  const loadLive = useCallback(async (id: string, apply = true) => {
    const snap = await api.inspect(id);
    liveInspect.current = snap;
    setLiveCursor(snap.cursor);
    if (apply && !scrubRef.current) setInspect(snap);
    const hist = await api.history(id);
    setHistory(hist);
    return snap;
  }, []);

  const loadScrub = useCallback(async (id: string, at: string) => {
    const snap = await api.inspect(id, at);
    setInspect(snap);
  }, []);

  useEffect(() => {
    void refreshProjects().catch((e) => notice(String(e.message || e)));
  }, [refreshProjects]);

  useEffect(() => {
    const el = stageRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      const r = el.getBoundingClientRect();
      setViewport({ w: r.width, h: r.height });
    });
    ro.observe(el);
    const r = el.getBoundingClientRect();
    setViewport({ w: r.width, h: r.height });
    return () => ro.disconnect();
  }, [projectId]);

  useEffect(() => {
    if (!projectId) {
      setInspect(null);
      setHistory([]);
      setSelected("");
      setScrubCursor(null);
      return;
    }
    let cancelled = false;
    setScrubCursor(null);
    setSelected("");
    setFittedFor("");
    void loadLive(projectId, true)
      .then((snap) => {
        if (cancelled) return;
        setInspect(snap);
      })
      .catch((e) => notice(String(e.message || e)));
    return () => {
      cancelled = true;
    };
  }, [projectId, loadLive]);

  // Live SSE
  useEffect(() => {
    if (!projectId) return;
    const ac = new AbortController();
    let after = cursorSeq(liveCursor);
    let stopped = false;

    const connect = () => {
      if (stopped) return;
      openProjectEvents(
        projectId,
        after,
        (ev) => {
          after = Math.max(after, ev.seq);
          setLiveCursor(ev.cursor);
          setHistory((h) => {
            if (h.some((x) => x.seq === ev.seq)) return h;
            return [...h, ev].sort((a, b) => a.seq - b.seq);
          });
          void api.inspect(projectId).then((snap) => {
            liveInspect.current = snap;
            setLiveCursor(snap.cursor);
            if (!scrubCursor) setInspect(snap);
          });
        },
        ac.signal,
      ).catch((e) => {
        if (ac.signal.aborted || stopped) return;
        if ((e as Error).name === "AbortError") return;
        window.setTimeout(connect, 1200);
      });
    };
    connect();
    return () => {
      stopped = true;
      ac.abort();
    };
    // intentionally omit liveCursor / scrubCursor to avoid reconnect storms
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [projectId]);

  // Fit camera once per project load
  useEffect(() => {
    if (!inspect || !projectId || fittedFor === projectId) return;
    if (!inspect.boxes.length) {
      setCamera({ x: viewport.w / 2, y: viewport.h / 2, zoom: 1 });
      setFittedFor(projectId);
      return;
    }
    let minX = Infinity,
      minY = Infinity,
      maxX = -Infinity,
      maxY = -Infinity;
    for (const b of inspect.boxes) {
      minX = Math.min(minX, b.pos_x);
      minY = Math.min(minY, b.pos_y);
      maxX = Math.max(maxX, b.pos_x + NODE_W);
      maxY = Math.max(maxY, b.pos_y + NODE_H);
    }
    setCamera(fitCamera({ minX, minY, maxX, maxY }, viewport.w, viewport.h, 100));
    setFittedFor(projectId);
  }, [inspect, projectId, fittedFor, viewport.w, viewport.h]);

  useEffect(() => {
    const down = (e: KeyboardEvent) => {
      if (e.code === "Space") spaceDown.current = true;
    };
    const up = (e: KeyboardEvent) => {
      if (e.code === "Space") spaceDown.current = false;
    };
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
    };
  }, []);

  const selectedBox = useMemo(
    () => inspect?.boxes.find((b) => b.id === selected) || null,
    [inspect, selected],
  );

  const sheetMode: "box" | "assistant" | null = assistantOpen
    ? "assistant"
    : selectedBox
      ? "box"
      : null;
  const sheetOpen = sheetMode !== null;

  const selectBox = useCallback(
    (id: string) => {
      setAssistantOpen(false);
      setSelected(id);
      const box = inspect?.boxes.find((b) => b.id === id);
      if (!box) return;
      // Stage will shrink by SHEET_W; pan so the box stays fully visible.
      const vw = Math.max(320, viewport.w - SHEET_W);
      setCamera((c) => keepBoxInView(c, box, vw, viewport.h));
    },
    [inspect, viewport.w, viewport.h],
  );

  const openAssistant = () => {
    setSelected("");
    setAssistantOpen(true);
  };

  const createProject = async (example: "" | "river-levels") => {
    try {
      const p = await api.createProject({
        name: example === "river-levels" ? "River levels" : "Untitled",
        example,
      });
      await refreshProjects();
      setProjectId(p.id);
    } catch (e) {
      notice(e instanceof Error ? e.message : String(e));
    }
  };

  const goLive = () => {
    setScrubCursor(null);
    if (liveInspect.current) setInspect(liveInspect.current);
    else if (projectId) void loadLive(projectId).then(setInspect);
  };

  const scrubTo = async (cursor: string) => {
    if (!projectId) return;
    if (cursor === liveCursor) {
      goLive();
      return;
    }
    setScrubCursor(cursor);
    try {
      await loadScrub(projectId, cursor);
    } catch (e) {
      notice(e instanceof Error ? e.message : String(e));
    }
  };

  const onWheel = (e: React.WheelEvent) => {
    e.preventDefault();
    const rect = stageRef.current!.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    if (e.ctrlKey || e.metaKey) {
      setCamera((c) => zoomAt(c, sx, sy, wheelZoomFactor(e.deltaY, e.deltaMode)));
    } else if (Math.abs(e.deltaX) > Math.abs(e.deltaY) || e.shiftKey) {
      setCamera((c) => panBy(c, -e.deltaX, -e.deltaY));
    } else {
      setCamera((c) => zoomAt(c, sx, sy, wheelZoomFactor(e.deltaY, e.deltaMode)));
    }
  };

  const onPointerDownStage = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement;
    if (
      target.closest(".node") ||
      target.closest(".side-sheet") ||
      target.closest(".add-menu")
    )
      return;
    setAddMenu(null);
    if (!e.altKey) {
      setSelected("");
      setAssistantOpen(false);
    }
    const rect = stageRef.current!.getBoundingClientRect();
    // Space or empty-canvas drag pans; double-click opens add menu.
    if (spaceDown.current || e.detail === 1) {
      drag.current = {
        mode: "pan",
        ox: e.clientX,
        oy: e.clientY,
        startX: camera.x,
        startY: camera.y,
        moved: false,
      };
      setPanning(true);
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    }

    if (e.detail === 2 && !isScrubbing) {
      const w = toWorld(camera, e.clientX - rect.left, e.clientY - rect.top);
      setAddMenu({ x: e.clientX - rect.left, y: e.clientY - rect.top, wx: w.x, wy: w.y });
    }
  };

  const onPointerMoveStage = (e: React.PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    const dx = e.clientX - d.ox;
    const dy = e.clientY - d.oy;
    if (Math.hypot(dx, dy) > 3) d.moved = true;
    if (d.mode === "pan") {
      setCamera((c) => ({ ...c, x: d.startX + dx, y: d.startY + dy }));
    } else if (d.mode === "box" && d.id && inspect && !isScrubbing) {
      const wdx = dx / camera.zoom;
      const wdy = dy / camera.zoom;
      setInspect({
        ...inspect,
        boxes: inspect.boxes.map((b) =>
          b.id === d.id ? { ...b, pos_x: d.startX + wdx, pos_y: d.startY + wdy } : b,
        ),
      });
    }
  };

  const onPointerUpStage = async (e: React.PointerEvent) => {
    const d = drag.current;
    drag.current = null;
    setPanning(false);
    if (!d) return;
    if (d.mode === "box" && d.id && d.moved && projectId && inspect && !isScrubbing) {
      const box = inspect.boxes.find((b) => b.id === d.id);
      if (box) {
        try {
          await api.patchBox(projectId, box.id, { pos_x: box.pos_x, pos_y: box.pos_y });
        } catch (err) {
          notice(err instanceof Error ? err.message : String(err));
          void loadLive(projectId).then((s) => !scrubCursor && setInspect(s));
        }
      }
    }
    void e;
  };

  const startBoxDrag = (e: React.PointerEvent, id: string) => {
    if (e.button !== 0 || isScrubbing) return;
    e.stopPropagation();
    const box = inspect?.boxes.find((b) => b.id === id);
    if (!box) return;
    selectBox(id);
    setAddMenu(null);
    drag.current = {
      mode: "box",
      id,
      ox: e.clientX,
      oy: e.clientY,
      startX: box.pos_x,
      startY: box.pos_y,
      moved: false,
    };
    stageRef.current?.setPointerCapture(e.pointerId);
  };

  if (!projectId) {
    return (
      <div className="studio">
        <div className="home">
          <div className="home-panel">
            <Brand />
            <h1>Spatial studio</h1>
            <p>Open a project. Instruments, edges, and publications live on one continuous canvas.</p>
            <div className="home-actions">
              <button type="button" onClick={() => void createProject("river-levels")}>
                <strong>River levels</strong>
                <span>seeded</span>
              </button>
              <button type="button" onClick={() => void createProject("")}>
                <strong>Blank project</strong>
                <span>empty</span>
              </button>
            </div>
            {projects.length > 0 && (
              <div className="home-list">
                {projects.map((p) => (
                  <button key={p.id} type="button" onClick={() => setProjectId(p.id)}>
                    <span>{p.name}</span>
                    <span className="mono" style={{ color: "var(--mute)", fontSize: 11 }}>
                      {p.slug}
                    </span>
                  </button>
                ))}
              </div>
            )}
          </div>
        </div>
      </div>
    );
  }

  return (
    <div
      className={`studio${isScrubbing ? " is-scrubbing" : ""}${sheetOpen ? " has-sheet" : ""}`}
    >
      <div className="topbar">
        <Brand />
        <ProjectSwitcher
          projects={projects}
          currentId={projectId}
          onSelect={setProjectId}
          onCreate={(ex) => void createProject(ex)}
        />
      </div>
      <div className="top-actions">
        <div className={`live-pill${isScrubbing ? " is-hist" : ""}`}>
          <span className="dot" />
          <span className="mono">{formatSeq(viewCursor)}</span>
          {isScrubbing && (
            <button type="button" onClick={goLive}>
              Live
            </button>
          )}
        </div>
        <button
          type="button"
          className={`ghost-btn${sheetMode === "assistant" ? " is-on" : ""}`}
          onClick={() => {
            if (assistantOpen) setAssistantOpen(false);
            else openAssistant();
          }}
        >
          Assistant
        </button>
        {!isScrubbing && (
          <button
            type="button"
            className="ghost-btn"
            onClick={() =>
              setAddMenu({
                x: viewport.w / 2,
                y: viewport.h / 2,
                wx: toWorld(camera, viewport.w / 2, viewport.h / 2).x,
                wy: toWorld(camera, viewport.w / 2, viewport.h / 2).y,
              })
            }
          >
            Add box
          </button>
        )}
      </div>

      <div
        className={`studio-stage${panning ? " is-panning" : ""}`}
        ref={stageRef}
        onWheel={onWheel}
        onPointerDown={onPointerDownStage}
        onPointerMove={onPointerMoveStage}
        onPointerUp={onPointerUpStage}
        onPointerCancel={onPointerUpStage}
      >
        {inspect && (
          <div
            className="studio-world"
            style={{
              transform: `translate(${camera.x}px, ${camera.y}px) scale(${camera.zoom})`,
            }}
          >
            <svg
              className="studio-edges"
              width={8000}
              height={8000}
              viewBox="-4000 -4000 8000 8000"
              style={{ left: -4000, top: -4000 }}
            >
              {inspect.edges.map((edge) => {
                const src = inspect.boxes.find((b) => b.id === edge.src_box_id);
                const dst = inspect.boxes.find((b) => b.id === edge.dst_box_id);
                if (!src || !dst) return null;
                const x1 = src.pos_x + NODE_W;
                const y1 = src.pos_y + NODE_H / 2;
                const x2 = dst.pos_x;
                const y2 = dst.pos_y + NODE_H / 2;
                const srcTone = execTone(src.execution?.status || "");
                const dstTone = execTone(dst.execution?.status || "");
                const fail = srcTone === "fail" || dstTone === "fail";
                const flow =
                  !isScrubbing && (srcTone === "run" || dstTone === "run");
                return (
                  <path
                    key={edge.id}
                    d={edgePath(x1, y1, x2, y2)}
                    className={fail ? "fail-link" : flow ? "flow" : ""}
                  />
                );
              })}
            </svg>

            {inspect.boxes.map((box) => {
              const tone = execTone(box.execution?.status || "");
              const reading = primaryReading(box, inspect.publications);
              const pubs =
                box.app_id === "publish_files"
                  ? publicationLines(box, inspect.publications)
                  : [];
              return (
                <div
                  key={box.id}
                  className={`node tone-${tone}${selected === box.id ? " is-selected" : ""}`}
                  style={{ left: box.pos_x, top: box.pos_y }}
                  onPointerDown={(e) => startBoxDrag(e, box.id)}
                  onClick={(e) => {
                    e.stopPropagation();
                    if (!drag.current?.moved) selectBox(box.id);
                  }}
                >
                  <div className="node-port in" />
                  <div className="node-port out" />
                  <div className="node-kicker">
                    <span className="node-app">{appLabel(box.app_id)}</span>
                    <span className="node-status mono">
                      {box.execution?.status || "idle"}
                    </span>
                  </div>
                  <h2 className="node-name">{box.name}</h2>
                  {pubs.length > 0 ? (
                    <div className="node-pubs">
                      {pubs.map((p) => (
                        <div key={p.slot}>
                          <div className="slot">{p.slot}</div>
                          {p.lines.map((line) => (
                            <div key={line} className="line">
                              {line}
                            </div>
                          ))}
                        </div>
                      ))}
                    </div>
                  ) : reading ? (
                    <div className="node-reading">
                      <span className="label">{reading.label}</span>
                      <span className="value">{reading.value}</span>
                    </div>
                  ) : null}
                </div>
              );
            })}
          </div>
        )}

        {addMenu && !isScrubbing && (
          <div
            className="add-menu"
            style={{ left: addMenu.x, top: addMenu.y }}
            onPointerDown={(e) => e.stopPropagation()}
          >
            {APP_CATALOG.map((app) => (
              <button
                key={app.id}
                type="button"
                onClick={() => {
                  void (async () => {
                    try {
                      await api.createBox(projectId, {
                        name: app.label,
                        app_id: app.id,
                        pos_x: addMenu.wx,
                        pos_y: addMenu.wy,
                        config:
                          app.id === "transform_data"
                            ? { expression: "." }
                            : {},
                      });
                      setAddMenu(null);
                      const snap = await loadLive(projectId);
                      setInspect(snap);
                    } catch (err) {
                      notice(err instanceof Error ? err.message : String(err));
                    }
                  })();
                }}
              >
                {app.label}
                <span className="hint">{app.hint}</span>
              </button>
            ))}
          </div>
        )}
      </div>

      {sheetOpen && (
        <aside className="side-sheet" aria-label={sheetMode === "assistant" ? "Assistant" : "Box editor"}>
          {sheetMode === "box" && selectedBox && inspect && (
            <InlineEditor
              box={selectedBox}
              inspect={inspect}
              readOnly={isScrubbing}
              onClose={() => setSelected("")}
              onPatch={async (body) => {
                await api.patchBox(projectId, selectedBox.id, body);
                const snap = await loadLive(projectId);
                setInspect(snap);
              }}
              onRun={async () => {
                await api.runBox(projectId, selectedBox.id);
                const snap = await loadLive(projectId);
                setInspect(snap);
                const hist = await api.history(projectId);
                setHistory(hist);
              }}
              onDelete={async () => {
                await api.deleteBox(projectId, selectedBox.id);
                setSelected("");
                const snap = await loadLive(projectId);
                setInspect(snap);
              }}
              onDeleteEdge={async (edgeId) => {
                await api.deleteEdge(projectId, edgeId);
                const snap = await loadLive(projectId);
                setInspect(snap);
              }}
              onConnect={async (body) => {
                await api.createEdge(projectId, body);
                const snap = await loadLive(projectId);
                setInspect(snap);
              }}
            />
          )}
          {sheetMode === "assistant" && (
            <Assistant
              projectId={projectId}
              onClose={() => setAssistantOpen(false)}
            />
          )}
        </aside>
      )}

      <TimeRuler
        events={history}
        liveCursor={liveCursor}
        viewCursor={viewCursor}
        onScrub={(c) => void scrubTo(c)}
        onLive={goLive}
      />
    </div>
  );
}
