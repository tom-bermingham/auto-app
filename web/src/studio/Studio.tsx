import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { MutableRefObject } from "react";
import { api, isRunResult, openProjectEvents } from "../api/client";
import type {
  ExampleId,
  ExampleInfo,
  HistoryEvent,
  Inspect,
  ProjectSummary,
  PurposeDef,
} from "../api/types";
import { APP_CATALOG, defaultConfigFor, exampleLabel } from "../api/types";
import {
  type Camera,
  fitCamera,
  focusBox,
  panBy,
  toScreen,
  toWorld,
  wheelZoomFactor,
  zoomAt,
} from "./camera";
import {
  NODE_H,
  NODE_H_COMPACT,
  NODE_W,
  attentionNote,
  boxSurface,
  classifyRole,
  compactCue,
  cursorSeq,
  exactView,
  execTone,
  formFieldValues,
  humanizeBoxTitle,
  purposeOf,
  roleDetail,
  transformSummary,
} from "./display";
import { Assistant } from "./Assistant";
import { BoxSurfaceView } from "./BoxSurface";
import { ExactDataModal } from "./ExactData";
import { InlineEditor } from "./InlineEditor";
import { Brand, ProjectSwitcher } from "./ProjectBar";
import { PurposeIcon } from "./PurposeIcon";
import { TimeRuler } from "./TimeRuler";

const SHEET_W = 320;
/** Prefer overview zoom so intermediaries start compressed. */
const OVERVIEW_MAX_ZOOM = 0.82;

/** Organic cubic with a soft vertical lift so links feel alive, not wireframe. */
function edgePath(
  x1: number,
  y1: number,
  x2: number,
  y2: number,
): string {
  const dx = Math.max(56, Math.abs(x2 - x1) * 0.48);
  const lift = Math.min(36, Math.abs(y2 - y1) * 0.18 + 10);
  const midY = (y1 + y2) / 2;
  const bend = y2 >= y1 ? -lift : lift;
  return `M ${x1} ${y1} C ${x1 + dx} ${y1 + bend * 0.35}, ${x2 - dx} ${midY + bend}, ${x2} ${y2}`;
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

function applyInspect(
  snap: Inspect,
  setInspect: (s: Inspect) => void,
  liveInspect: MutableRefObject<Inspect | null>,
  scrubbing: boolean,
) {
  liveInspect.current = snap;
  if (!scrubbing) setInspect(snap);
}

export default function Studio() {
  const stageRef = useRef<HTMLDivElement>(null);
  const [projects, setProjects] = useState<ProjectSummary[]>([]);
  const [examples, setExamples] = useState<ExampleInfo[]>([]);
  const [projectId, setProjectId] = useState("");
  const [inspect, setInspect] = useState<Inspect | null>(null);
  const [history, setHistory] = useState<HistoryEvent[]>([]);
  const [liveCursor, setLiveCursor] = useState("main@0");
  const [scrubCursor, setScrubCursor] = useState<string | null>(null);
  const [selected, setSelected] = useState("");
  const [camera, setCamera] = useState<Camera>({ x: 0, y: 0, zoom: OVERVIEW_MAX_ZOOM });
  const [viewport, setViewport] = useState({ w: 1440, h: 900 });
  const [panning, setPanning] = useState(false);
  const [assistantOpen, setAssistantOpen] = useState(false);
  const [addMenu, setAddMenu] = useState<{ x: number; y: number; wx: number; wy: number } | null>(null);
  const [fittedFor, setFittedFor] = useState("");
  const [runningIds, setRunningIds] = useState<Set<string>>(new Set());
  const [exactBoxId, setExactBoxId] = useState<string | null>(null);
  const [booting, setBooting] = useState(true);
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
  const lastClick = useRef<{ id: string; t: number }>({ id: "", t: 0 });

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

  // Boot: load examples + projects; auto-seed coast-weather when empty
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const [catalog, list] = await Promise.all([
          api.examples().catch(() => ({ examples: [] as ExampleInfo[] })),
          api.projects(),
        ]);
        if (cancelled) return;
        setExamples(catalog.examples || []);
        setProjects(list);
        if (list.length === 0) {
          const p = await api.createProject({
            name: "Coast & Weather",
            example: "coast-weather",
          });
          if (cancelled) return;
          const refreshed = await api.projects();
          if (cancelled) return;
          setProjects(refreshed);
          setProjectId(p.id);
        }
      } catch (e) {
        notice(e instanceof Error ? e.message : String(e));
      } finally {
        if (!cancelled) setBooting(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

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

  // Live SSE — history events + box.updated + run.finished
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
        (frame) => {
          if (frame.type === "event") {
            const ev = frame.event;
            after = Math.max(after, ev.seq);
            setLiveCursor(ev.cursor);
            setHistory((h) => {
              if (h.some((x) => x.seq === ev.seq)) return h;
              return [...h, ev].sort((a, b) => a.seq - b.seq);
            });
            void api.inspect(projectId).then((snap) => {
              applyInspect(snap, setInspect, liveInspect, !!scrubRef.current);
              setLiveCursor(snap.cursor);
            });
          } else if (frame.type === "box.updated") {
            const box = frame.box;
            setInspect((prev) => {
              if (!prev || scrubRef.current) return prev;
              const next = {
                ...prev,
                boxes: prev.boxes.map((b) => (b.id === box.id ? { ...b, ...box } : b)),
              };
              liveInspect.current = next;
              return next;
            });
            if (liveInspect.current && scrubRef.current) {
              const base = liveInspect.current;
              liveInspect.current = {
                ...base,
                boxes: base.boxes.map((b) => (b.id === box.id ? { ...b, ...box } : b)),
              };
            }
          } else if (frame.type === "run.finished") {
            const snap = frame.result.inspect;
            liveInspect.current = snap;
            setLiveCursor(snap.cursor);
            after = Math.max(after, cursorSeq(snap.cursor));
            if (!scrubRef.current) setInspect(snap);
            void api.history(projectId).then(setHistory).catch(() => undefined);
          }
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

  // Fit camera once per project load — overview zoom compresses intermediaries
  useEffect(() => {
    if (!inspect || !projectId || fittedFor === projectId) return;
    if (!inspect.boxes.length) {
      setCamera({ x: viewport.w / 2, y: viewport.h / 2, zoom: OVERVIEW_MAX_ZOOM });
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
    setCamera(
      fitCamera({ minX, minY, maxX, maxY }, viewport.w, viewport.h, 100, OVERVIEW_MAX_ZOOM),
    );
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

  const exactBox = useMemo(
    () => (exactBoxId && inspect ? inspect.boxes.find((b) => b.id === exactBoxId) || null : null),
    [exactBoxId, inspect],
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
      const vw = Math.max(320, viewport.w - SHEET_W);
      setCamera((c) => keepBoxInView(c, box, vw, viewport.h));
    },
    [inspect, viewport.w, viewport.h],
  );

  const openAssistant = () => {
    setSelected("");
    setAssistantOpen(true);
  };

  const createProject = async (example: ExampleId) => {
    try {
      const p = await api.createProject({
        name: exampleLabel(example),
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

  const runBoxDirect = async (boxId: string, body?: Record<string, unknown>) => {
    if (!projectId || isScrubbing) return;
    setRunningIds((s) => new Set(s).add(boxId));
    try {
      const box = inspect?.boxes.find((b) => b.id === boxId);
      let payload = body;
      if (!payload) {
        if (box?.app_id === "input_form") {
          payload = { ...formFieldValues(box), propagate: true };
        } else {
          payload = { propagate: true };
        }
      }
      const result = await api.runBox(projectId, boxId, payload);
      if (isRunResult(result)) {
        liveInspect.current = result.inspect;
        setLiveCursor(result.inspect.cursor);
        setInspect(result.inspect);
      } else {
        const snap = await loadLive(projectId);
        setInspect(snap);
      }
      const hist = await api.history(projectId);
      setHistory(hist);
    } catch (e) {
      notice(e instanceof Error ? e.message : String(e));
    } finally {
      setRunningIds((s) => {
        const n = new Set(s);
        n.delete(boxId);
        return n;
      });
    }
  };

  const changePurpose = async (boxId: string, purpose: PurposeDef) => {
    if (!projectId || !inspect) return;
    const box = inspect.boxes.find((b) => b.id === boxId);
    if (!box || box.app_id === purpose.id) return;
    const edgesIn = inspect.edges.filter((e) => e.dst_box_id === boxId);
    const edgesOut = inspect.edges.filter((e) => e.src_box_id === boxId);
    await api.deleteBox(projectId, boxId);
    const created = await api.createBox(projectId, {
      name: box.name,
      app_id: purpose.id,
      pos_x: box.pos_x,
      pos_y: box.pos_y,
      config: defaultConfigFor(purpose.id),
    });
    for (const e of edgesIn) {
      await api.createEdge(projectId, {
        src_box_id: e.src_box_id,
        dst_box_id: created.id,
        alias: e.alias,
        filename: e.filename,
      });
    }
    for (const e of edgesOut) {
      await api.createEdge(projectId, {
        src_box_id: created.id,
        dst_box_id: e.dst_box_id,
        alias: e.alias,
        filename: e.filename,
      });
    }
    const snap = await loadLive(projectId);
    setInspect(snap);
    setSelected(created.id);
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

  const nudgeZoom = (dir: 1 | -1) => {
    const sx = viewport.w / 2;
    const sy = viewport.h / 2;
    setCamera((c) => zoomAt(c, sx, sy, dir > 0 ? 1.12 : 1 / 1.12));
  };

  const onPointerDownStage = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement;
    if (
      target.closest(".node") ||
      target.closest(".side-sheet") ||
      target.closest(".add-menu") ||
      target.closest(".zoom-control") ||
      target.closest(".exact-overlay")
    )
      return;
    setAddMenu(null);
    if (!e.altKey) {
      setSelected("");
      setAssistantOpen(false);
    }
    const rect = stageRef.current!.getBoundingClientRect();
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
    const target = e.target as HTMLElement;
    if (target.closest(".node-run") || target.closest(".node-data") || target.closest("a")) return;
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

  const onBoxClick = (e: React.MouseEvent, id: string, role: ReturnType<typeof classifyRole>) => {
    e.stopPropagation();
    if (drag.current?.moved) return;
    const now = Date.now();
    const dbl = lastClick.current.id === id && now - lastClick.current.t < 380;
    lastClick.current = { id, t: now };
    if (dbl && role === "intermediary") {
      const box = inspect?.boxes.find((b) => b.id === id);
      if (box) {
        const vw = sheetOpen ? Math.max(320, viewport.w - SHEET_W) : viewport.w;
        setCamera(focusBox(box, vw, viewport.h, 1.2));
      }
      selectBox(id);
      return;
    }
    selectBox(id);
  };

  if (booting && !projectId) {
    return (
      <div className="studio">
        <div className="home">
          <div className="home-panel">
            <Brand />
            <h1>Opening studio</h1>
            <p>Preparing a living canvas…</p>
          </div>
        </div>
      </div>
    );
  }

  if (!projectId) {
    return (
      <div className="studio">
        <div className="home">
          <div className="home-panel">
            <Brand />
            <h1>Open a project</h1>
            <p>Instruments and live readings share one calm canvas.</p>
            <div className="home-actions">
              {(examples.length
                ? examples
                : [
                    {
                      id: "coast-weather",
                      name: "Coast & Weather",
                      tagline: "Live coastal weather",
                    },
                  ]
              ).map((ex) => (
                <button
                  key={ex.id}
                  type="button"
                  onClick={() => void createProject(ex.id as ExampleId)}
                >
                  <strong>{ex.name}</strong>
                  <span>{ex.tagline}</span>
                </button>
              ))}
              <button type="button" onClick={() => void createProject("")}>
                <strong>Blank canvas</strong>
                <span>empty</span>
              </button>
            </div>
            {projects.length > 0 && (
              <div className="home-list">
                {projects.map((p) => (
                  <button key={p.id} type="button" onClick={() => setProjectId(p.id)}>
                    <span>{p.name}</span>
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
          examples={examples}
          currentId={projectId}
          onSelect={setProjectId}
          onCreate={(ex) => void createProject(ex)}
        />
      </div>
      <div className="top-actions">
        <button
          type="button"
          className={`ghost-btn${sheetMode === "assistant" ? " is-on" : ""}`}
          onClick={() => {
            if (assistantOpen) setAssistantOpen(false);
            else openAssistant();
          }}
        >
          Ask
        </button>
        {!isScrubbing && (
          <button
            type="button"
            className="ghost-btn"
            aria-label="New instrument"
            onClick={() =>
              setAddMenu({
                x: viewport.w / 2,
                y: viewport.h / 2,
                wx: toWorld(camera, viewport.w / 2, viewport.h / 2).x,
                wy: toWorld(camera, viewport.w / 2, viewport.h / 2).y,
              })
            }
          >
            +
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
                const srcRole = classifyRole(src, inspect.edges, inspect.publications);
                const dstRole = classifyRole(dst, inspect.edges, inspect.publications);
                const srcH =
                  srcRole === "intermediary" && roleDetail(srcRole, camera.zoom) < 0.35
                    ? NODE_H_COMPACT
                    : NODE_H;
                const dstH =
                  dstRole === "intermediary" && roleDetail(dstRole, camera.zoom) < 0.35
                    ? NODE_H_COMPACT
                    : NODE_H;
                const x1 = src.pos_x + NODE_W;
                const y1 = src.pos_y + srcH / 2;
                const x2 = dst.pos_x;
                const y2 = dst.pos_y + dstH / 2;
                const srcTone = execTone(src.execution?.status || "");
                const dstTone = execTone(dst.execution?.status || "");
                const fail = srcTone === "fail" || dstTone === "fail";
                const flow =
                  !isScrubbing && (srcTone === "run" || dstTone === "run" || runningIds.has(src.id) || runningIds.has(dst.id));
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
              const note = attentionNote(box);
              const role = classifyRole(box, inspect.edges, inspect.publications);
              const detail = roleDetail(role, camera.zoom);
              const purpose = purposeOf(box.app_id);
              const surface = boxSurface(box, inspect.publications, inspect.boxes);
              const cue = compactCue(box, inspect.publications, surface);
              const summary = transformSummary(box);
              const exact = exactView(box, inspect.publications);
              const isRunning = runningIds.has(box.id) || tone === "run";
              const compact = role === "intermediary" && detail < 0.55;

              return (
                <div
                  key={box.id}
                  className={`node tone-${tone} role-${role}${selected === box.id ? " is-selected" : ""}${compact ? " is-compact" : ""}${isRunning ? " is-running" : ""}`}
                  style={
                    {
                      left: box.pos_x,
                      top: box.pos_y,
                      "--detail": String(detail),
                    } as React.CSSProperties
                  }
                  onPointerDown={(e) => startBoxDrag(e, box.id)}
                  onClick={(e) => onBoxClick(e, box.id, role)}
                  data-role={role}
                  data-app={box.app_id}
                >
                  <div className="node-port in" />
                  <div className="node-port out" />

                  <div className="node-actions">
                    <button
                      type="button"
                      className={`node-run${isRunning ? " is-pulse" : ""}`}
                      aria-label={`Run ${humanizeBoxTitle(box.name)}`}
                      title="Run"
                      disabled={isScrubbing || isRunning}
                      onPointerDown={(e) => e.stopPropagation()}
                      onClick={(e) => {
                        e.stopPropagation();
                        void runBoxDirect(box.id);
                      }}
                    >
                      <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden>
                        <path d="M3.2 1.8v8.4L10 6Z" fill="currentColor" />
                      </svg>
                      <span className="node-run-label">Run</span>
                    </button>
                    <button
                      type="button"
                      className="node-data"
                      aria-label={`Data for ${humanizeBoxTitle(box.name)}`}
                      title="Data"
                      onPointerDown={(e) => e.stopPropagation()}
                      onClick={(e) => {
                        e.stopPropagation();
                        setExactBoxId(box.id);
                      }}
                    >
                      Data
                      <span className="count">{exact.itemCount}</span>
                    </button>
                  </div>

                  <div className="node-head">
                    <div className="node-purpose">
                      <PurposeIcon icon={purpose.icon} size={12} />
                      <span>{purpose.label}</span>
                    </div>
                    {note && <span className="node-note">{note}</span>}
                  </div>
                  <h2 className="node-name">{humanizeBoxTitle(box.name)}</h2>

                  <div className="node-compact-cue" aria-hidden={detail > 0.55}>
                    <span className="reading-value">{cue}</span>
                  </div>

                  <div className="node-preview" aria-hidden={detail < 0.2}>
                    {summary && role === "intermediary" && (
                      <p className="node-summary">{summary}</p>
                    )}
                    <BoxSurfaceView surface={surface} />
                  </div>
                </div>
              );
            })}
          </div>
        )}

        <div className="zoom-control" aria-label="Zoom">
          <button type="button" aria-label="Zoom out" onClick={() => nudgeZoom(-1)}>
            −
          </button>
          <span className="zoom-readout">{Math.round(camera.zoom * 100)}%</span>
          <button type="button" aria-label="Zoom in" onClick={() => nudgeZoom(1)}>
            +
          </button>
        </div>

        {addMenu && !isScrubbing && (
          <div
            className="add-menu purpose-picker"
            style={{ left: addMenu.x, top: addMenu.y }}
            onPointerDown={(e) => e.stopPropagation()}
          >
            <p className="add-menu-title">Choose a purpose</p>
            {APP_CATALOG.map((app) => (
              <button
                key={app.id}
                type="button"
                className="purpose-tile"
                onClick={() => {
                  void (async () => {
                    try {
                      await api.createBox(projectId, {
                        name: app.label,
                        app_id: app.id,
                        pos_x: addMenu.wx,
                        pos_y: addMenu.wy,
                        config: defaultConfigFor(app.id),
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
                <PurposeIcon icon={app.icon} size={16} />
                <span>
                  <strong>{app.label}</strong>
                  <span className="hint">{app.hint}</span>
                </span>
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
              onRun={async (body) => {
                await runBoxDirect(selectedBox.id, body);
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
              onOpenData={() => setExactBoxId(selectedBox.id)}
              onChangePurpose={(purpose) => changePurpose(selectedBox.id, purpose)}
            />
          )}
          {sheetMode === "assistant" && (
            <Assistant
              projectId={projectId}
              onClose={() => setAssistantOpen(false)}
              onApplied={async () => {
                const snap = await loadLive(projectId);
                setInspect(snap);
              }}
            />
          )}
        </aside>
      )}

      {exactBox && inspect && (
        <ExactDataModal
          view={exactView(exactBox, inspect.publications)}
          onClose={() => setExactBoxId(null)}
        />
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
