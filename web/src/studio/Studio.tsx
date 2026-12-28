import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { MutableRefObject } from "react";
import {
  ApiError,
  api,
  isBoxMutationResult,
  isRunResult,
  openProjectEvents,
} from "../api/client";
import type {
  ExampleId,
  ExampleInfo,
  HistoryEvent,
  Inspect,
  ProjectSummary,
  PurposeDef,
} from "../api/types";
import {
  APP_CATALOG,
  aiConfiguredFromHealth,
  defaultConfigFor,
  exampleLabel,
} from "../api/types";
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
  boxSurface,
  classifyRole,
  compactCue,
  cursorSeq,
  exactView,
  execTone,
  formConfigWithValues,
  formFieldValues,
  humanizeBoxTitle,
  isCompactZoom,
  primaryContent,
  purposeOf,
  statusErrorPill,
  transformSummary,
  variationDelta,
} from "./display";
import { trackBoxHistoryValue } from "./boxHistorySession";
import { Assistant } from "./Assistant";
import { BoxSurfaceView } from "./BoxSurface";
import { ExactDataModal } from "./ExactData";
import { InlineEditor } from "./InlineEditor";
import { Brand, ProjectSwitcher } from "./ProjectBar";
import { PurposeIcon } from "./PurposeIcon";
import { TimeRuler } from "./TimeRuler";

const SHEET_W = 320;
/** Default fit zoom — full visual instruments (compact only below 65%). */
const OVERVIEW_MAX_ZOOM = 0.82;
/** Click vs drag: movement beyond this (screen px) counts as a drag. */
const DRAG_THRESHOLD_PX = 4;
/** Invisible port hit radius in screen pixels (around the visible dot). */
const PORT_HIT_PX = 20;
/** Snap / magnetic radius while dragging a wire (screen px). */
const PORT_MAGNET_PX = 28;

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

/** Approximate cubic midpoint for the Disconnect pill. */
function edgeMidpoint(
  x1: number,
  y1: number,
  x2: number,
  y2: number,
): { x: number; y: number } {
  const dx = Math.max(56, Math.abs(x2 - x1) * 0.48);
  const lift = Math.min(36, Math.abs(y2 - y1) * 0.18 + 10);
  const midY = (y1 + y2) / 2;
  const bend = y2 >= y1 ? -lift : lift;
  const c1x = x1 + dx;
  const c1y = y1 + bend * 0.35;
  const c2x = x2 - dx;
  const c2y = midY + bend;
  const t = 0.5;
  const u = 1 - t;
  return {
    x: u * u * u * x1 + 3 * u * u * t * c1x + 3 * u * t * t * c2x + t * t * t * x2,
    y: u * u * u * y1 + 3 * u * u * t * c1y + 3 * u * t * t * c2y + t * t * t * y2,
  };
}

function boxHeight(
  box: Inspect["boxes"][number],
  edges: Inspect["edges"],
  pubs: Inspect["publications"],
  zoom: number,
): number {
  const role = classifyRole(box, edges, pubs);
  return role === "intermediary" && isCompactZoom(zoom) ? NODE_H_COMPACT : NODE_H;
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
  const [selectedEdgeId, setSelectedEdgeId] = useState("");
  const [draggingBoxId, setDraggingBoxId] = useState("");
  const [wireDraft, setWireDraft] = useState<{
    srcId: string;
    x1: number;
    y1: number;
    x2: number;
    y2: number;
    hoverDstId: string | null;
  } | null>(null);
  const [portHotId, setPortHotId] = useState<string | null>(null);
  const [aiConfigured, setAiConfigured] = useState<boolean | null>(null);
  const drag = useRef<{
    mode: "pan" | "box" | "wire";
    id?: string;
    ox: number;
    oy: number;
    startX: number;
    startY: number;
    moved: boolean;
    pointerId?: number;
  } | null>(null);
  const spaceDown = useRef(false);
  const liveInspect = useRef<Inspect | null>(null);
  const lastClick = useRef<{ id: string; t: number }>({ id: "", t: 0 });
  /** Survives past pointerup so click handlers can ignore drag releases. */
  const lastGestureMoved = useRef(false);
  const cameraRef = useRef(camera);
  cameraRef.current = camera;
  const wireDraftRef = useRef(wireDraft);
  wireDraftRef.current = wireDraft;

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

  const refreshAiHealth = useCallback(async () => {
    try {
      const h = await api.health();
      const flag = aiConfiguredFromHealth(h);
      // Older Blood builds omit AI flags — treat absent as not configured so
      // Ask never fails silently for first-time setup.
      setAiConfigured(flag ?? false);
      return flag ?? false;
    } catch {
      setAiConfigured(false);
      return false;
    }
  }, []);

  // Boot: health + examples + projects; honor ?project=; auto-seed coast-weather when empty
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const [, catalog, list] = await Promise.all([
          refreshAiHealth(),
          api.examples().catch(() => ({ examples: [] as ExampleInfo[] })),
          api.projects(),
        ]);
        if (cancelled) return;
        setExamples(catalog.examples || []);
        setProjects(list);
        const fromUrl =
          typeof window !== "undefined"
            ? new URLSearchParams(window.location.search).get("project") || ""
            : "";
        if (fromUrl && list.some((p) => p.id === fromUrl)) {
          setProjectId(fromUrl);
        } else if (list.length === 0) {
          const p = await api.createProject({
            name: "Coast & Weather",
            example: "coast-weather",
          });
          if (cancelled) return;
          const refreshed = await api.projects();
          if (cancelled) return;
          setProjects(refreshed);
          setProjectId(p.id);
        } else if (fromUrl && !list.some((p) => p.id === fromUrl) && list[0]) {
          // Unknown id in URL — open first project rather than dropping to home.
          setProjectId(list[0].id);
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
  }, [refreshAiHealth]);

  // Keep active project in the URL so reloads stay on the same canvas.
  // Wait until boot finishes so we never strip ?project= before it is read.
  useEffect(() => {
    if (typeof window === "undefined" || booting) return;
    const url = new URL(window.location.href);
    if (!projectId) {
      if (url.searchParams.has("project")) {
        url.searchParams.delete("project");
        const q = url.searchParams.toString();
        window.history.replaceState(
          {},
          "",
          `${url.pathname}${q ? `?${q}` : ""}${url.hash}`,
        );
      }
      return;
    }
    if (url.searchParams.get("project") === projectId) return;
    url.searchParams.set("project", projectId);
    window.history.replaceState(
      {},
      "",
      `${url.pathname}?${url.searchParams.toString()}${url.hash}`,
    );
  }, [projectId, booting]);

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
      setSelectedEdgeId("");
      setScrubCursor(null);
      return;
    }
    let cancelled = false;
    setScrubCursor(null);
    setSelected("");
    setSelectedEdgeId("");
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
          } else if (frame.type === "box.created") {
            const box = frame.box;
            setInspect((prev) => {
              if (!prev || scrubRef.current) return prev;
              if (prev.boxes.some((b) => b.id === box.id)) return prev;
              const next = { ...prev, boxes: [...prev.boxes, box] };
              liveInspect.current = next;
              return next;
            });
          } else if (frame.type === "project.updated") {
            const snap = frame.inspect;
            liveInspect.current = snap;
            setLiveCursor(snap.cursor);
            after = Math.max(after, cursorSeq(snap.cursor));
            if (!scrubRef.current) setInspect(snap);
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

  // Keep an in-session history trail for every box so reactive downstream
  // recomputes remain inspectable even when /history has no separate entry yet.
  useEffect(() => {
    if (!inspect) return;
    for (const box of inspect.boxes) {
      const pubs = inspect.publications.filter((p) => p.box_id === box.id);
      const updatedAt = pubs.reduce((m, p) => Math.max(m, p.updated_at_ms || 0), 0);
      trackBoxHistoryValue(box.id, primaryContent(box, inspect.publications), {
        status: box.execution?.status || "succeeded",
        timestamp: updatedAt || Date.now(),
      });
    }
  }, [inspect]);

  // Fit camera once per project load — default fit keeps full instruments visible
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

  const deleteSelectedEdge = useCallback(async () => {
    if (!projectId || !selectedEdgeId || isScrubbing) return;
    const id = selectedEdgeId;
    setSelectedEdgeId("");
    try {
      await api.deleteEdge(projectId, id);
      const snap = await loadLive(projectId);
      setInspect(snap);
    } catch (e) {
      notice(e instanceof Error ? e.message : String(e));
    }
  }, [projectId, selectedEdgeId, isScrubbing, loadLive]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Backspace" && e.key !== "Delete") return;
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable)) {
        return;
      }
      if (!selectedEdgeId) return;
      e.preventDefault();
      void deleteSelectedEdge();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selectedEdgeId, deleteSelectedEdge]);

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
      setSelectedEdgeId("");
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
    setSelectedEdgeId("");
    setAssistantOpen(true);
    void refreshAiHealth();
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

  const applyMutationInspect = (snap: Inspect) => {
    liveInspect.current = snap;
    setLiveCursor(snap.cursor);
    if (!scrubRef.current) setInspect(snap);
  };

  const patchBoxDirect = async (
    boxId: string,
    body: {
      name?: string;
      pos_x?: number;
      pos_y?: number;
      config?: Record<string, unknown>;
      auto_propagate?: boolean;
    },
  ) => {
    if (!projectId || isScrubbing) return;
    const result = await api.patchBox(projectId, boxId, body);
    if (isBoxMutationResult(result)) {
      applyMutationInspect(result.inspect);
      return result;
    }
    const snap = await loadLive(projectId);
    applyMutationInspect(snap);
    return result;
  };

  const duplicateBoxDirect = async (boxId: string) => {
    if (!projectId || isScrubbing) return;
    const result = await api.duplicateBox(projectId, boxId);
    applyMutationInspect(result.inspect);
    setSelected(result.box.id);
    setAssistantOpen(false);
    const hist = await api.history(projectId).catch(() => null);
    if (hist) setHistory(hist);
    return result;
  };

  const commitFormField = async (boxId: string, field: string, next: string | number) => {
    if (!projectId || isScrubbing) return;
    const box = (liveInspect.current || inspect)?.boxes.find((b) => b.id === boxId);
    if (!box || box.app_id !== "input_form") return;
    const current = formFieldValues(box);
    const values = { ...current, [field]: next };
    try {
      await patchBoxDirect(boxId, {
        config: formConfigWithValues(box, values),
        auto_propagate: true,
      });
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
      const message = e instanceof Error ? e.message : String(e);
      const code = e instanceof ApiError ? e.code : undefined;
      // Surface Refresh / HTTP / AI errors on the card itself without blanking value.
      setInspect((prev) => {
        if (!prev) return prev;
        return {
          ...prev,
          boxes: prev.boxes.map((b) => {
            if (b.id !== boxId) return b;
            const summary =
              code || message
                ? { code: code || "", message }
                : b.execution?.summary ?? null;
            return {
              ...b,
              execution: {
                status: "error",
                error: message,
                summary,
              },
            };
          }),
        };
      });
      notice(message);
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

  const findInputPortNear = useCallback(
    (clientX: number, clientY: number, excludeSrcId?: string) => {
      if (!inspect || !stageRef.current) return null;
      const rect = stageRef.current.getBoundingClientRect();
      const sx = clientX - rect.left;
      const sy = clientY - rect.top;
      const cam = cameraRef.current;
      let best: { id: string; wx: number; wy: number; dist: number } | null = null;
      for (const box of inspect.boxes) {
        if (box.id === excludeSrcId) continue;
        const h = boxHeight(box, inspect.edges, inspect.publications, cam.zoom);
        const wx = box.pos_x;
        const wy = box.pos_y + h / 2;
        const screen = toScreen(cam, wx, wy);
        const dist = Math.hypot(screen.x - sx, screen.y - sy);
        if (dist <= PORT_MAGNET_PX && (!best || dist < best.dist)) {
          best = { id: box.id, wx, wy, dist };
        }
      }
      return best;
    },
    [inspect],
  );

  const onPointerDownStage = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement;
    if (
      target.closest(".node") ||
      target.closest(".side-sheet") ||
      target.closest(".add-menu") ||
      target.closest(".zoom-control") ||
      target.closest(".exact-overlay") ||
      target.closest(".wire-disconnect") ||
      target.closest(".edge-hit")
    )
      return;
    setAddMenu(null);
    if (!e.altKey) {
      setSelected("");
      setSelectedEdgeId("");
      setAssistantOpen(false);
    }
    const rect = stageRef.current!.getBoundingClientRect();

    if (e.detail === 2 && !isScrubbing) {
      const w = toWorld(camera, e.clientX - rect.left, e.clientY - rect.top);
      setAddMenu({ x: e.clientX - rect.left, y: e.clientY - rect.top, wx: w.x, wy: w.y });
      return;
    }

    if (spaceDown.current || e.detail === 1) {
      lastGestureMoved.current = false;
      drag.current = {
        mode: "pan",
        ox: e.clientX,
        oy: e.clientY,
        startX: camera.x,
        startY: camera.y,
        moved: false,
        pointerId: e.pointerId,
      };
      setPanning(true);
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    }
  };

  const onPointerMoveStage = (e: React.PointerEvent) => {
    const d = drag.current;
    if (!d) {
      // Soft port highlight when idle pointer nears a port
      if (!wireDraft && inspect) {
        const nearIn = findInputPortNear(e.clientX, e.clientY);
        // Also check outputs
        let nearOut: string | null = null;
        if (stageRef.current) {
          const rect = stageRef.current.getBoundingClientRect();
          const sx = e.clientX - rect.left;
          const sy = e.clientY - rect.top;
          const cam = cameraRef.current;
          let best = PORT_HIT_PX + 1;
          for (const box of inspect.boxes) {
            const h = boxHeight(box, inspect.edges, inspect.publications, cam.zoom);
            const wx = box.pos_x + NODE_W;
            const wy = box.pos_y + h / 2;
            const screen = toScreen(cam, wx, wy);
            const dist = Math.hypot(screen.x - sx, screen.y - sy);
            if (dist < best) {
              best = dist;
              nearOut = box.id;
            }
          }
          if (best > PORT_HIT_PX) nearOut = null;
        }
        const hot = nearIn ? `in:${nearIn.id}` : nearOut ? `out:${nearOut}` : null;
        setPortHotId((prev) => (prev === hot ? prev : hot));
      }
      return;
    }
    const dx = e.clientX - d.ox;
    const dy = e.clientY - d.oy;
    if (Math.hypot(dx, dy) > DRAG_THRESHOLD_PX) {
      d.moved = true;
      lastGestureMoved.current = true;
    }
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
    } else if (d.mode === "wire" && d.id && stageRef.current) {
      const rect = stageRef.current.getBoundingClientRect();
      const cam = cameraRef.current;
      const world = toWorld(cam, e.clientX - rect.left, e.clientY - rect.top);
      const snap = findInputPortNear(e.clientX, e.clientY, d.id);
      setWireDraft((prev) =>
        prev
          ? {
              ...prev,
              x2: snap ? snap.wx : world.x,
              y2: snap ? snap.wy : world.y,
              hoverDstId: snap?.id ?? null,
            }
          : prev,
      );
      setPortHotId(snap ? `in:${snap.id}` : null);
    }
  };

  const onPointerUpStage = async (e: React.PointerEvent) => {
    const d = drag.current;
    drag.current = null;
    setPanning(false);
    setDraggingBoxId("");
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

    if (d.mode === "wire" && d.id && projectId && !isScrubbing) {
      const draft = wireDraftRef.current;
      const snap = findInputPortNear(e.clientX, e.clientY, d.id);
      const dstId = snap?.id || draft?.hoverDstId || null;
      setWireDraft(null);
      setPortHotId(null);
      if (dstId && dstId !== d.id) {
        try {
          await api.createEdge(projectId, {
            src_box_id: d.id,
            dst_box_id: dstId,
            alias: "in",
            filename: "",
          });
          const snapInspect = await loadLive(projectId);
          setInspect(snapInspect);
        } catch (err) {
          notice(err instanceof Error ? err.message : String(err));
        }
      }
    }
  };

  const startBoxDrag = (e: React.PointerEvent, id: string) => {
    if (e.button !== 0 || isScrubbing) return;
    const target = e.target as HTMLElement;
    if (
      target.closest(".node-run") ||
      target.closest(".node-data") ||
      target.closest(".node-dup") ||
      target.closest(".node-status") ||
      target.closest(".form-stepper") ||
      target.closest(".form-step") ||
      target.closest(".form-step-input") ||
      target.closest(".form-step-value") ||
      target.closest(".node-port") ||
      target.closest("a") ||
      target.closest("input") ||
      target.closest("button")
    )
      return;
    e.stopPropagation();
    const box = inspect?.boxes.find((b) => b.id === id);
    if (!box) return;
    selectBox(id);
    setAddMenu(null);
    lastGestureMoved.current = false;
    drag.current = {
      mode: "box",
      id,
      ox: e.clientX,
      oy: e.clientY,
      startX: box.pos_x,
      startY: box.pos_y,
      moved: false,
      pointerId: e.pointerId,
    };
    setDraggingBoxId(id);
    // Capture on the stage so fast drags never drop when the pointer leaves the node.
    stageRef.current?.setPointerCapture(e.pointerId);
  };

  const startWireDrag = (e: React.PointerEvent, srcId: string) => {
    if (e.button !== 0 || isScrubbing) return;
    e.stopPropagation();
    e.preventDefault();
    const box = inspect?.boxes.find((b) => b.id === srcId);
    if (!box || !inspect) return;
    const h = boxHeight(box, inspect.edges, inspect.publications, camera.zoom);
    const x1 = box.pos_x + NODE_W;
    const y1 = box.pos_y + h / 2;
    setSelected("");
    setSelectedEdgeId("");
    setAssistantOpen(false);
    setAddMenu(null);
    setWireDraft({ srcId, x1, y1, x2: x1, y2: y1, hoverDstId: null });
    lastGestureMoved.current = false;
    drag.current = {
      mode: "wire",
      id: srcId,
      ox: e.clientX,
      oy: e.clientY,
      startX: x1,
      startY: y1,
      moved: false,
      pointerId: e.pointerId,
    };
    stageRef.current?.setPointerCapture(e.pointerId);
  };

  const onBoxClick = (e: React.MouseEvent, id: string, role: ReturnType<typeof classifyRole>) => {
    e.stopPropagation();
    if (lastGestureMoved.current) return;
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

  const selectEdge = (edgeId: string) => {
    // Keep the box sheet open when selecting a wire — wiring lives on the canvas.
    setAssistantOpen(false);
    setSelectedEdgeId(edgeId);
  };

  const selectedEdgeGeometry = useMemo(() => {
    if (!inspect || !selectedEdgeId) return null;
    const edge = inspect.edges.find((ed) => ed.id === selectedEdgeId);
    if (!edge) return null;
    const src = inspect.boxes.find((b) => b.id === edge.src_box_id);
    const dst = inspect.boxes.find((b) => b.id === edge.dst_box_id);
    if (!src || !dst) return null;
    const srcH = boxHeight(src, inspect.edges, inspect.publications, camera.zoom);
    const dstH = boxHeight(dst, inspect.edges, inspect.publications, camera.zoom);
    const x1 = src.pos_x + NODE_W;
    const y1 = src.pos_y + srcH / 2;
    const x2 = dst.pos_x;
    const y2 = dst.pos_y + dstH / 2;
    return { edge, mid: edgeMidpoint(x1, y1, x2, y2) };
  }, [inspect, selectedEdgeId, camera.zoom]);

  if (booting && !projectId) {
    return (
      <div className="studio">
        <div className="home">
          <div className="home-panel">
            <Brand />
            <h1>Opening AUTO</h1>
            <p>Getting your canvas ready…</p>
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
            <p>Your data and the steps that shape it, on one canvas.</p>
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
                <span>Start from scratch</span>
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
            aria-label="Add a box"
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
                const srcH = boxHeight(src, inspect.edges, inspect.publications, camera.zoom);
                const dstH = boxHeight(dst, inspect.edges, inspect.publications, camera.zoom);
                const x1 = src.pos_x + NODE_W;
                const y1 = src.pos_y + srcH / 2;
                const x2 = dst.pos_x;
                const y2 = dst.pos_y + dstH / 2;
                const d = edgePath(x1, y1, x2, y2);
                const srcTone = execTone(src.execution?.status || "");
                const dstTone = execTone(dst.execution?.status || "");
                const fail = srcTone === "fail" || dstTone === "fail";
                const flow =
                  !isScrubbing &&
                  (srcTone === "run" ||
                    dstTone === "run" ||
                    runningIds.has(src.id) ||
                    runningIds.has(dst.id));
                const selected = selectedEdgeId === edge.id;
                return (
                  <g key={edge.id} className={selected ? "is-selected-edge" : ""}>
                    <path
                      d={d}
                      className="edge-hit"
                      onPointerDown={(ev) => {
                        ev.stopPropagation();
                        if (ev.button !== 0) return;
                        selectEdge(edge.id);
                      }}
                    />
                    <path
                      d={d}
                      className={`edge-stroke${fail ? " fail-link" : ""}${flow ? " flow" : ""}${selected ? " is-selected" : ""}`}
                    />
                  </g>
                );
              })}
              {wireDraft && (
                <path
                  d={edgePath(wireDraft.x1, wireDraft.y1, wireDraft.x2, wireDraft.y2)}
                  className="edge-stroke wire-draft"
                />
              )}
            </svg>

            {selectedEdgeGeometry && !isScrubbing && (
              <button
                type="button"
                className="wire-disconnect"
                style={{
                  left: selectedEdgeGeometry.mid.x,
                  top: selectedEdgeGeometry.mid.y,
                }}
                onPointerDown={(ev) => ev.stopPropagation()}
                onClick={(ev) => {
                  ev.stopPropagation();
                  void deleteSelectedEdge();
                }}
              >
                Disconnect
              </button>
            )}

            {inspect.boxes.map((box) => {
              const tone = execTone(box.execution?.status || "");
              const errPill = statusErrorPill(box);
              const role = classifyRole(box, inspect.edges, inspect.publications);
              const compact =
                role === "intermediary" && isCompactZoom(camera.zoom);
              // Above the compact threshold, force full detail so instruments
              // (allocation bar, gauges, hour pills) are never clipped at fit zoom.
              const detail = compact ? 0 : 1;
              const purpose = purposeOf(box.app_id);
              const surface = boxSurface(
                box,
                inspect.publications,
                inspect.boxes,
                inspect.edges,
              );
              const cue = compactCue(box, inspect.publications, surface);
              const summary = transformSummary(box);
              const exact = exactView(box, inspect.publications);
              const delta = variationDelta(box, inspect.boxes, inspect.publications);
              const isRunning = runningIds.has(box.id) || tone === "run";
              const isStale = box.stale === true;
              const seriesHover =
                surface.kind === "series" &&
                (/hourly/i.test(box.name) || box.app_id === "fetch_data");

              const inHot =
                portHotId === `in:${box.id}` || wireDraft?.hoverDstId === box.id;
              const outHot =
                portHotId === `out:${box.id}` || wireDraft?.srcId === box.id;

              return (
                <div
                  key={box.id}
                  className={`node tone-${tone} role-${role}${selected === box.id ? " is-selected" : ""}${compact ? " is-compact" : ""}${isRunning ? " is-running" : ""}${draggingBoxId === box.id ? " is-dragging" : ""}${isStale ? " is-stale" : ""}`}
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
                  <button
                    type="button"
                    className={`node-port in${inHot ? " is-hot" : ""}`}
                    aria-label={`Input for ${humanizeBoxTitle(box.name)}`}
                    tabIndex={-1}
                    onPointerDown={(e) => {
                      // Inputs receive wires; don't start a drag from here.
                      e.stopPropagation();
                    }}
                  />
                  <button
                    type="button"
                    className={`node-port out${outHot ? " is-hot" : ""}`}
                    aria-label={`Output from ${humanizeBoxTitle(box.name)}`}
                    tabIndex={-1}
                    onPointerDown={(e) => startWireDrag(e, box.id)}
                  />

                  <div className="node-actions">
                    <button
                      type="button"
                      className={`node-run${isRunning ? " is-pulse" : ""}`}
                      aria-label={`Refresh ${humanizeBoxTitle(box.name)}`}
                      title="Refresh"
                      disabled={isScrubbing || isRunning}
                      onPointerDown={(e) => e.stopPropagation()}
                      onClick={(e) => {
                        e.stopPropagation();
                        void runBoxDirect(box.id);
                      }}
                    >
                      <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden>
                        <path
                          d="M11.5 7a4.5 4.5 0 1 1-1.2-3.05"
                          fill="none"
                          stroke="currentColor"
                          strokeWidth="1.6"
                          strokeLinecap="round"
                        />
                        <path
                          d="M10.2 1.6v3.1h-3"
                          fill="none"
                          stroke="currentColor"
                          strokeWidth="1.6"
                          strokeLinecap="round"
                          strokeLinejoin="round"
                        />
                      </svg>
                      <span className="node-run-label">Refresh</span>
                    </button>
                    {selected === box.id && !isScrubbing && (
                      <button
                        type="button"
                        className="node-dup"
                        aria-label={`Duplicate ${humanizeBoxTitle(box.name)}`}
                        title="Duplicate"
                        onPointerDown={(e) => e.stopPropagation()}
                        onClick={(e) => {
                          e.stopPropagation();
                          void duplicateBoxDirect(box.id).catch((err) =>
                            notice(err instanceof Error ? err.message : String(err)),
                          );
                        }}
                      >
                        <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden>
                          <rect
                            x="4.5"
                            y="4.5"
                            width="7"
                            height="7"
                            rx="1.2"
                            fill="none"
                            stroke="currentColor"
                            strokeWidth="1.4"
                          />
                          <path
                            d="M3 9.5H2.5A1.5 1.5 0 0 1 1 8V2.5A1.5 1.5 0 0 1 2.5 1H8A1.5 1.5 0 0 1 9.5 2.5V3"
                            fill="none"
                            stroke="currentColor"
                            strokeWidth="1.4"
                            strokeLinecap="round"
                          />
                        </svg>
                      </button>
                    )}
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
                  </div>
                  <h2 className="node-name">{humanizeBoxTitle(box.name)}</h2>

                  {/* Dedicated status slot — error takes precedence, sits with Out of date */}
                  <div className="node-status" aria-live="polite">
                    {errPill && (
                      <div className="status-error-block">
                        <span className="status-pill is-error">{errPill.pill}</span>
                        {errPill.detail && (
                          <span className="status-error-detail">{errPill.detail}</span>
                        )}
                      </div>
                    )}
                    {isStale && (
                      <button
                        type="button"
                        className="status-pill is-stale"
                        disabled={isScrubbing || isRunning}
                        onPointerDown={(e) => e.stopPropagation()}
                        onClick={(e) => {
                          e.stopPropagation();
                          void runBoxDirect(box.id);
                        }}
                      >
                        Out of date · Refresh
                      </button>
                    )}
                    {delta && <p className="variation-delta">{delta}</p>}
                  </div>

                  <div className="node-compact-cue" aria-hidden={!compact}>
                    <span className="reading-value">{cue}</span>
                  </div>

                  <div
                    className={`node-preview${surface.kind === "form" || surface.kind === "hour_status" || seriesHover ? " is-interactive" : ""}`}
                    aria-hidden={compact}
                  >
                    {summary && role === "intermediary" && (
                      <p className="node-summary">{summary}</p>
                    )}
                    <BoxSurfaceView
                      surface={surface}
                      readOnly={isScrubbing}
                      seriesHover={seriesHover}
                      onFormCommit={
                        box.app_id === "input_form" && !isScrubbing
                          ? (field, next) => {
                              void commitFormField(box.id, field, next);
                            }
                          : undefined
                      }
                    />
                  </div>
                </div>
              );
            })}
          </div>
        )}

        {inspect && inspect.boxes.length === 0 && !isScrubbing && !addMenu && (
          <div className="canvas-empty" aria-live="polite">
            <h2>Nothing here yet</h2>
            <p>
              Add a box to hold some data, such as a table, a few settings, or a
              live source, then connect boxes so each one shows what it makes
              from the others.
            </p>
            <button
              type="button"
              className="canvas-empty-add"
              onClick={() =>
                setAddMenu({
                  x: viewport.w / 2,
                  y: viewport.h / 2,
                  wx: toWorld(camera, viewport.w / 2, viewport.h / 2).x,
                  wy: toWorld(camera, viewport.w / 2, viewport.h / 2).y,
                })
              }
            >
              Add a box
            </button>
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
            <p className="add-menu-title">Add a box</p>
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
              projectId={projectId}
              readOnly={isScrubbing}
              onClose={() => setSelected("")}
              onPatch={async (body) => {
                await patchBoxDirect(selectedBox.id, body);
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
              onDuplicate={async () => {
                await duplicateBoxDirect(selectedBox.id);
              }}
              onOpenData={() => setExactBoxId(selectedBox.id)}
              onChangePurpose={(purpose) => changePurpose(selectedBox.id, purpose)}
            />
          )}
          {sheetMode === "assistant" && (
            <Assistant
              projectId={projectId}
              onClose={() => setAssistantOpen(false)}
              aiConfigured={aiConfigured}
              onRecheckAi={async () => {
                await refreshAiHealth();
              }}
              onApplied={async () => {
                const snap = await loadLive(projectId);
                setInspect(snap);
                await refreshAiHealth();
              }}
            />
          )}
        </aside>
      )}

      {exactBox && inspect && (
        <ExactDataModal
          view={exactView(exactBox, inspect.publications)}
          projectId={projectId}
          boxId={exactBox.id}
          valueFingerprint={(() => {
            try {
              return JSON.stringify(exactBox.value ?? null);
            } catch {
              return String(exactBox.value);
            }
          })()}
          updatedAt={inspect.publications
            .filter((p) => p.box_id === exactBox.id)
            .reduce((m, p) => Math.max(m, p.updated_at_ms || 0), 0)}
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
