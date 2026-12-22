import { createRoot } from "react-dom/client";
import { useEffect, useRef, useState } from "react";
import {
  Activity,
  ArrowRight,
  Box,
  ChevronDown,
  Command,
  Download,
  Folder,
  KeyRound,
  LogOut,
  Maximize,
  Minus,
  Plus,
  Search,
  Terminal,
  X,
  Play,
  Undo2,
  Redo2,
  Trash2,
  Upload,
  Files,
  Clock,
  Globe,
  Braces,
  TextSearch,
  PanelTop,
  FileInput,
  Sparkles,
} from "lucide-react";
import { SpatialEngine } from "./engine";
import { Submission, PublicPage } from "./public_form/Submission";
import { api, useResource, warn } from "./hud/client";
import { Inspector } from "./hud/Inspector";
import { Viewer } from "./hud/Files";

import { BookOpen, GitBranch, ListTree, Pause, CircleDot } from "lucide-react";
import { Logbook, Brief, Past, Review } from "./History";
import { Composer, examples } from "./Composer";
import { Views, Mobile } from "./Views";
import { Cameras } from "./Cameras";
import { Readings } from "./Readings";

import { Presence } from "./Presence";
import { Instruments } from "./Instruments";
import { ClockBar } from "./Clock";
import { Ellipsis, Link2 } from "lucide-react";

const icons: Record<string, typeof Box> = {
  input_form: FileInput,
  asset_table: Files,
  ai_search: TextSearch,
  ai_prompt: Sparkles,
  fetch_data: Globe,
  transform_data: Braces,
  publish_files: PanelTop,
  timer: Clock,
};
function Brand() {
  return (
    <strong className="brand">
      <svg width="23" height="20" viewBox="0 0 23 20" fill="currentColor">
        <path d="M0 19 10 1h4L4 19zm8 0 7.8-14L23 19h-4.7l-2.6-5.5-3 5.5Z" />
      </svg>
      AUTO
    </strong>
  );
}
function address() {
  const match = location.pathname.match(
    /^\/projects\/([^/]+)\/(canvas|views\/([^/]+))\/?$/,
  );
  const params = new URLSearchParams(location.search);
  return {
    pid: match?.[1] || location.hash.slice(1),
    at: params.get("at") || "",
    time: params.get("time") || "",
    view: match?.[3] || "",
  };
}
function copyLink() {
  const url = location.href;
  if (!navigator.clipboard) return void prompt("Copy this link", url);
  navigator.clipboard
    .writeText(url)
    .then(() => warn("Link copied. Access stays the same."))
    .catch(() => prompt("Copy this link", url));
}
export default function Studio({ session }: { session: any }) {
  const canvas = useRef<HTMLCanvasElement>(null),
    engine = useRef<SpatialEngine | null>(null),
    importer = useRef<HTMLInputElement>(null);
  const [pid, project] = useState(""),
    [graph, setGraph] = useState<any>(),
    [selected, select] = useState(""),
    [modal, dialog] = useState<any>(),
    [search, query] = useState("");
  const [stream, append] = useState(""),
    [peers, roster] = useState<any[]>([]),
    [metrics, measure] = useState<any>({}),
    [online, connect] = useState(false),
    [tail, toggle] = useState(false);
  const [rev, reload] = useState(0);
  const projects = useResource("projects", rev)?.projects,
    templates = useResource("templates")?.templates || [],
    apps = useResource("apps")?.apps || [],
    stats = useResource(session.user?.role === "admin" ? "engine/stats" : "");
  const viewer = session.user?.role === "viewer";
  const [at, seek] = useState(""),
    [time, setTime] = useState(""),
    [viewId, view] = useState(""),
    [problem, issue] = useState("");
  const [editing, edit] = useState(""),
    [ready, loaded] = useState("");
  const addressFor = (id: string, key: string) =>
    id ? "/projects/" + id + (key ? "/views/" + key : "/canvas") : "/";
  const focusView = (key: string) => {
    if (viewId !== key)
      history.pushState(null, "", addressFor(pid, key) + location.search);
    view(key);
  };
  useEffect(() => {
    edit("");
  }, [pid, selected, at]);
  useEffect(() => {
    document.documentElement.classList.toggle("spatial", !!pid);
    return () => document.documentElement.classList.remove("spatial");
  }, [pid]);

  const [epoch, bump] = useState(0);
  const [archive, preserve] = useState<any[]>([]);
  useEffect(() => preserve([]), [pid]);
  const latest = useResource(
    pid ? "v2/projects/" + pid + "/history" : "",
    epoch,
    6000,
  );
  const timeline = latest && {
    ...latest,
    history: [
      ...latest.history,
      ...archive.filter(
        (e) => e.pid === pid && e.seq < latest.history.at(-1)?.seq,
      ),
    ],
  };
  function earlier() {
    const before = timeline.history.at(-1)?.seq;
    if (!before) return;
    api("v2/projects/" + pid + "/history?before=" + before)
      .then((r) =>
        preserve(
          [...timeline.history, ...r.history].map((e) => ({ ...e, pid })),
        ),
      )
      .catch(warn);
  }
  const lock = !!at || viewer;
  const refresh = () => bump((t) => t + 1);
  const [proposalOverlay, setProposalOverlay] = useState<any>(null);
  const syncLive = async () => {
    if (!pid || at) return refresh();
    try {
      const g = await api("projects/" + pid + "/graph");
      setGraph(g);
      engine.current?.syncLive(g);
    } catch (e) {
      warn(e);
    }
    refresh();
  };
  function go(next: string) {
    issue("");
    setTime("");
    seek(next);
    if (!next) history.replaceState(null, "", addressFor(pid, viewId));
    close();
    refresh();
  }
  async function create(name: string, example?: string) {
    const v = await api("v2/projects", "POST", { name, example });
    const id = v.project?.id || v.id;
    reload((n) => n + 1);
    choose(id);
    return id;
  }
  const box = graph?.boxes.find((b: any) => b.id === selected);
  function open(title: string, data?: any) {
    query("");
    dialog({ title, data });
  }
  function close() {
    dialog(null);
  }
  function choose(id: string) {
    seek("");
    setTime("");
    view("");
    issue("");
    if (id !== pid) setGraph(null);
    history.pushState(null, "", addressFor(id, ""));
    project(id);
    close();
  }
  function created(data: any) {
    reload((n) => n + 1);
    choose(data.project.id);
  }
  function submit(b: any, r?: any) {
    if (!lock)
      open(r && b.config?.review ? "Review changes" : "Quick run", { b, r });
  }
  useEffect(() => {
    const change = () => {
      const loc = address();
      close();
      issue("");
      seek(loc.at);
      setTime(loc.time);
      project(loc.pid);
      view(loc.view);
      if (loc.pid && location.hash)
        history.replaceState(null, "", addressFor(loc.pid, ""));
    };
    change();
    window.addEventListener("popstate", change);
    return () => window.removeEventListener("popstate", change);
  }, []);
  useEffect(() => {
    let alive = true;
    const read = new AbortController();
    select("");
    edit("");
    connect(false);
    if (!at || graph?.project.id !== pid) setGraph(null);
    roster([]);
    measure({});
    if (!pid) return;
    function event(type: string, v: any) {
      if (!alive && !at) return;
      switch (type) {
        case "graph":
          setGraph(v);
          break;
        case "connected":
          connect(v);
          break;
        case "peers":
          roster(v);
          break;
        case "telemetry":
          measure(v);
          break;
        case "error":
          warn(v);
          break;
        case "edge":
          open("Connection", v);
          break;
        case "select":
          select(v || "");
          append("");
          engine.current?.focus(v);
          break;
        case "state":
          setGraph(
            (g: any) =>
              g && { ...g, box_states: { ...g.box_states, [v.id]: v } },
          );
          break;
        case "stream":
          append((s) => (s + v.text).slice(-65536));
          break;
        case "open":
          if (lock) break;
          api(`boxes/${v}`)
            .then((d) => {
              if (alive && d.box.app_id === "input_form")
                submit(
                  d.box,
                  d.recent_runs.find(
                    ([r]: any) => r.state === "waiting_human",
                  )?.[0],
                );
            })
            .catch(warn);
      }
    }
    const key = "auto-camera-" + session.user?.id + "-" + pid;
    const load = async () => {
      const g = await api(
        at
          ? "v2/projects/" +
              pid +
              "/snapshot?at=" +
              encodeURIComponent(at) +
              (time ? "&time=" + encodeURIComponent(time) : "")
          : "projects/" + pid + "/graph",
        "GET",
        undefined,
        read.signal,
      );
      if (!alive) return;
      if (at) {
        g.box_states = {};
        for (const x of g.executions) {
          if (g.box_states[x.box_id]) continue;
          const state = [
            "idle",
            "waiting_inputs",
            "queued",
            "waiting_human",
            "running",
            "succeeded",
            "failed",
            "cancelled",
          ].indexOf(x.state);
          g.box_states[x.box_id] = {
            state: Math.max(state, 0),
            evidence: true,
          };
        }
      }
      issue("");
      loaded(at);
      if (at) {
        const loc = address();
        const q = new URLSearchParams({ at: g.at || g.cursor, time: g.time });
        history.replaceState(null, "", addressFor(pid, loc.view) + "?" + q);
      }
      setGraph(g);
      if (engine.current?.historical && at) {
        engine.current.loadSnapshot(g);
        return;
      }
      engine.current = new SpatialEngine(canvas.current!, g, event, !!at, lock);
      const saved = JSON.parse(localStorage.getItem(key) || "null");
      if (saved && g.boxes.length) {
        const c = engine.current.camera;
        Object.assign(c, saved);
        c.stop();
      }
    };
    load().catch((e) => {
      if (alive) {
        issue(
          at
            ? "This moment isn’t available. Check the date or return to now."
            : "This project is unavailable. Check your access or return Home.",
        );
      }
    });
    return () => {
      alive = false;
      read.abort();
    };
  }, [pid, at, time, at ? epoch : 0]);
  useEffect(() => {
    const key = "auto-camera-" + session.user?.id + "-" + pid;
    const store = () => {
      const e = engine.current;
      if (e && e.space.boxes.size) {
        const { x, y, z } = e.camera;
        localStorage.setItem(key, JSON.stringify({ x, y, z }));
      }
    };
    window.addEventListener("pagehide", store);
    return () => {
      window.removeEventListener("pagehide", store);
      store();
      engine.current?.destroy();
      engine.current = null;
    };
  }, [pid, !!at]);
  useEffect(() => {
    function key(e: KeyboardEvent) {
      if (e.key === "Escape") {
        e.preventDefault();
        if (editing) edit("");
        else if (modal) close();
        else engine.current?.select(null);
      }
      if (modal && !(e.target as HTMLElement)?.closest("[role=dialog]"))
        e.stopImmediatePropagation();
    }
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [modal, editing]);
  const add = (a: any) => {
    const e = engine.current;
    if (!e || lock) return;
    const center = e.center();
    let x = center.x - 111,
      y = center.y - 54;
    while (
      graph.boxes.some(
        (b: any) => Math.abs(b.pos_x - x) < 235 && Math.abs(b.pos_y - y) < 126,
      )
    )
      y += 145;
    e.command({ op: "create_box", app_id: a.id, x, y });
    close();
  };
  const mode = modal?.title;
  const edge =
    mode === "Connection" && graph?.edges.find((e: any) => e.id === modal.data);
  const selectedApp = apps.find((a: any) => a.id === box?.app_id);
  const projectList = (projects || []).filter((p: any) =>
    p.name.toLowerCase().includes(search.toLowerCase()),
  );
  const historyMode =
    !!at && (graph?.branch === "main" || graph?.branch !== at);
  const waiting = ready !== at;
  function jump(b: any) {
    const e = engine.current;
    if (e) {
      const c = e.camera;
      c.tx = b.pos_x + 111;
      c.ty = b.pos_y + 54;
      c.tz = 1;
      e.select(b.id);
      e.dirty();
    }
    close();
  }
  const enable = async (b: any) => {
    if (
      !confirm(
        (b.enabled ? "Turn off " : "Allow ") +
          b.name +
          "? " +
          (b.enabled
            ? "New work will stop."
            : b.config.url ||
              b.config.prompt ||
              b.config.slots?.map((s: any) => s.slot_name).join(", ") ||
              "This tool can now act when it receives work."),
      )
    )
      return;
    const v = await api("v2/projects/" + pid + "/activations", "POST", {
      box_id: b.id,
      revision: b.config_rev,
      enabled: !b.enabled,
    });
    setGraph((g: any) => ({
      ...g,
      boxes: g.boxes.map((x: any) => (x.id === b.id ? { ...x, ...v.box } : x)),
    }));
    refresh();
  };
  return (
    <div
      className={
        "workroom" +
        (historyMode ? " looking-back" : "") +
        (pid ? " in-project" : " at-home")
      }
    >
      <canvas
        className="workspace"
        hidden={!pid || !!problem}
        ref={canvas}
        tabIndex={0}
        aria-label="Project canvas"
      />
      <div className="bar top left">
        {pid ? (
          <button
            title="Home"
            aria-label="Home"
            className="home-mark"
            onClick={() => choose("")}
          >
            <Presence small />
          </button>
        ) : (
          <Brand />
        )}
        <button className="project-name" onClick={() => open("Projects")}>
          {pid ? graph?.project.name || "Opening…" : "Projects"}{" "}
          <ChevronDown size={14} />
        </button>
        {pid && graph && (
          <>
            <button title="Project brief" onClick={() => open("Brief")}>
              <BookOpen size={15} />
              Brief
            </button>
            <button
              title="Project options"
              onClick={() => open("Project options")}
            >
              <Ellipsis size={18} />
            </button>
          </>
        )}
      </div>
      <div className="bar top right">
        {peers.length > 1 && pid && !at && engine.current && timeline && (
          <Cameras
            pid={pid}
            engine={engine.current}
            count={peers.length}
            seq={timeline.history[0]?.seq}
          />
        )}
        {pid && (
          <button title="Copy link" onClick={copyLink} disabled={waiting}>
            <Link2 size={17} />
          </button>
        )}
        {pid && graph && (
          <button title="Find a tool" onClick={() => open("Find a tool")}>
            <Search size={17} />
          </button>
        )}
        {!lock && (
          <button
            className="new-btn"
            onClick={() => open(pid ? "Add a tool" : "New project")}
          >
            <Plus size={17} />
            {pid ? "Add" : "New project"}
          </button>
        )}
      </div>
      {session.restored_paused && (
        <div className="paused">
          Restored copy · Check pending work before resuming.
        </div>
      )}
      {problem && (
        <div className="unavailable">
          <p>{problem}</p>
          <button onClick={() => (at ? go("") : choose(""))}>
            {at ? "Back to now" : "Home"}
          </button>
        </div>
      )}
      {pid && graph && !problem && (
        <>
          <Instruments
            draft={!!at && !historyMode && !viewer}
            graph={graph}
            at={at}
            engine={engine.current}
            selected={selected}
            lock={lock}
            edit={edit}
            enable={enable}
            open={open}
          />
          {proposalOverlay && engine.current && (
            <ProposalOverlay
              overlay={proposalOverlay}
              graph={graph}
              engine={engine.current}
            />
          )}
          <Views
            key={pid}
            pid={pid}
            graph={graph}
            session={session}
            at={at ? graph.cursor || at : ""}
            selected={selected}
            engine={engine.current}
            viewId={viewId}
            focusView={focusView}
          />

          <div className="bar bottom right">
            {!lock && (
              <>
                <button
                  title="Undo"
                  onClick={() => engine.current?.command({ op: "undo" })}
                >
                  <Undo2 size={15} />
                </button>
                <button
                  title="Redo"
                  onClick={() => engine.current?.command({ op: "redo" })}
                >
                  <Redo2 size={15} />
                </button>
                <i />
              </>
            )}
            <button title="Zoom out" onClick={() => engine.current?.zoom(0.8)}>
              <Minus size={16} />
            </button>
            <button title="Fit canvas" onClick={() => engine.current?.fit()}>
              <Maximize size={15} />
            </button>
            <button title="Zoom in" onClick={() => engine.current?.zoom(1.25)}>
              <Plus size={16} />
            </button>
          </div>
          {editing === "Draft" && box && at && !historyMode && !viewer && (
            <div className="shade edit-scrim">
              <Past
                box={box}
                graph={graph}
                go={go}
                close={() => edit("")}
                viewer={viewer}
              />
            </div>
          )}
          {editing && box && !lock && (
            <div
              className="shade edit-scrim"
              onMouseDown={(e) => {
                if (e.target === e.currentTarget) edit("");
              }}
            >
              <Inspector
                key={selected}
                box={box}
                userId={session.user.id}
                state={graph.box_states?.[selected]}
                stream={stream}
                engine={engine.current}
                close={() => edit("")}
                app={selectedApp}
                open={submit}
                view={(f: any) => open("File preview", f)}
                initial={editing}
                enable={enable}
              />
            </div>
          )}
        </>
      )}
      {!problem && (
        <Composer
          clock={
            pid && graph ? (
              <ClockBar
                timeline={timeline}
                at={at}
                go={go}
                graph={graph}
                view={viewId}
                actor={session.user.id}
                open={() => open("History")}
                earlier={earlier}
              />
            ) : null
          }
          activeView={viewId}
          actor={session.user.id}
          pid={pid}
          graph={graph}
          at={at}
          box={box}
          viewer={viewer}
          create={create}
          go={go}
          refresh={syncLive}
          engine={engine.current}
          onProposalChange={setProposalOverlay}
        />
      )}
      <input
        ref={importer}
        hidden
        type="file"
        accept=".toml,.zst"
        onChange={(e) => {
          const f = e.target.files?.[0];
          if (f) api("v2/imports", "POST", f).then(created).catch(warn);
          e.target.value = "";
        }}
      />
      {modal && (
        <div
          className="shade"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) close();
          }}
        >
          <section
            className={
              "panel dialog " +
              (["File preview", "Review changes", "History"].includes(mode)
                ? "wide"
                : "")
            }
            key={mode}
            role="dialog"
            aria-modal="true"
            aria-label={mode}
          >
            <header>
              <h2>
                {mode === "File preview" ? modal.data.display_name : mode}
              </h2>
              <button title="Close" onClick={close}>
                <X size={17} />
              </button>
            </header>
            {mode === "History" && (
              <Logbook
                chosen={at ? graph : undefined}
                timeline={timeline}
                earlier={earlier}
                pid={pid}
                at={at}
                lock={viewer}
                go={go}
              />
            )}
            {mode === "Brief" && (
              <Brief pid={pid} at={at} lock={lock} close={close} />
            )}
            {mode === "Review changes" && !lock && (
              <Review pid={pid} run={modal.data.r} close={close} />
            )}
            {mode === "Projects" && (
              <>
                {projects?.length > 5 && (
                  <input
                    placeholder="Find a project"
                    value={search}
                    onChange={(e) => query(e.target.value)}
                  />
                )}
                {projectList.map((p: any) => (
                  <button
                    key={p.id}
                    className="row"
                    onClick={() => choose(p.id)}
                  >
                    <Folder size={17} />
                    {p.name}
                    {p.id === pid && <small>Open</small>}
                  </button>
                ))}
                {!projectList.length && (
                  <p>
                    {search ? "No matches." : "Your projects will appear here."}
                  </p>
                )}
                {!viewer && (
                  <footer className="project-actions">
                    <button onClick={() => importer.current?.click()}>
                      <Upload size={15} />
                      Import
                    </button>
                    <button
                      className="primary"
                      onClick={() => open("New project")}
                    >
                      <Plus size={16} />
                      New project
                    </button>
                  </footer>
                )}
              </>
            )}
            {mode === "Project options" && (
              <>
                <button className="row" onClick={() => open("History")}>
                  History
                </button>
                {!lock && (
                  <button
                    className="row"
                    onClick={() => open("Rename project")}
                  >
                    Rename project
                  </button>
                )}
                <button
                  className="row"
                  onClick={() =>
                    location.assign(
                      "/api/v2/projects/" +
                        pid +
                        "/exports?bundle=true" +
                        (at ? "&at=" + encodeURIComponent(graph.cursor) : ""),
                    )
                  }
                >
                  Export project
                </button>
                {!lock && (
                  <button
                    className="row danger"
                    onClick={() => {
                      if (confirm("Archive " + graph.project.name + "?"))
                        api("projects/" + pid, "DELETE")
                          .then(() => {
                            reload((n) => n + 1);
                            choose("");
                          })
                          .catch(warn);
                    }}
                  >
                    Archive project
                  </button>
                )}
              </>
            )}
            {mode === "Add a tool" && (
              <div className="tools-grid">
                {apps.map((a: any) => {
                  const Icon = icons[a.id] || Box;
                  return (
                    <button key={a.id} onClick={() => add(a)}>
                      <Icon size={20} />
                      {a.name}
                    </button>
                  );
                })}
              </div>
            )}
            {mode === "Find a tool" && (
              <>
                <input
                  autoFocus
                  placeholder="Search by name"
                  value={search}
                  onChange={(e) => query(e.target.value)}
                />
                {graph.boxes
                  .filter((b: any) =>
                    b.name.toLowerCase().includes(search.toLowerCase()),
                  )
                  .map((b: any) => (
                    <button className="row" key={b.id} onClick={() => jump(b)}>
                      {b.name}
                      <small>
                        {graph.edges
                          .filter((e: any) => e.source_box_id === b.id)
                          .map(
                            (e: any) =>
                              " → " +
                              graph.boxes.find(
                                (d: any) => d.id === e.dest_box_id,
                              )?.name,
                          )}
                      </small>
                    </button>
                  ))}
              </>
            )}
            {(mode === "New project" || mode === "Rename project") && (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  const rename = mode === "Rename project";
                  if (!rename) {
                    create(
                      String(new FormData(e.currentTarget).get("name")),
                    ).catch(warn);
                    return;
                  }
                  api(
                    rename ? `projects/${pid}` : "projects",
                    rename ? "PATCH" : "POST",
                    Object.fromEntries(new FormData(e.currentTarget)),
                  )
                    .then((d) => {
                      if (rename) setGraph({ ...graph, project: d.project });
                      created(d);
                    })
                    .catch(warn);
                }}
              >
                <label>
                  Project name
                  <input
                    name="name"
                    defaultValue={
                      mode === "Rename project" ? graph?.project.name : ""
                    }
                    autoFocus
                    required
                  />
                </label>
                <button className="primary">
                  Save <ArrowRight size={15} />
                </button>
              </form>
            )}
            {mode === "Quick run" && (
              <Submission
                config={modal.data.b.config}
                send={async (form) => {
                  const { b, r } = modal.data;
                  await api(
                    r?.state === "waiting_human"
                      ? `executions/${r.id}/submit`
                      : `boxes/${b.id}/runs`,
                    "POST",
                    form,
                  );
                  close();
                  warn("Submission accepted");
                }}
              />
            )}
            {mode === "File preview" && <Viewer file={modal.data} />}
            {edge && (
              <>
                <button
                  onClick={() => {
                    close();
                    window.dispatchEvent(
                      new CustomEvent("auto-lens", {
                        detail: { box: edge.source_box_id, edge: edge.id },
                      }),
                    );
                  }}
                >
                  View what passed here
                </button>
                <p>
                  {
                    graph.boxes.find((b: any) => b.id === edge.source_box_id)
                      ?.name
                  }{" "}
                  →{" "}
                  {
                    graph.boxes.find((b: any) => b.id === edge.dest_box_id)
                      ?.name
                  }
                </p>
              </>
            )}
            {edge && !lock && edge.kind === "data" && (
              <Policy
                edge={edge}
                box={graph.boxes.find((b: any) => b.id === edge.dest_box_id)}
                close={close}
              />
            )}
            {edge && !lock && (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  engine.current?.command({
                    op: "update_edge",
                    edge_id: edge.id,
                    ...Object.fromEntries(new FormData(e.currentTarget)),
                  });
                  close();
                }}
              >
                {["alias", "filename_filter", "media_type_filter"].map((k) => (
                  <label key={k}>
                    {k.replaceAll("_", " ")}
                    <input name={k} defaultValue={edge[k] || ""} />
                  </label>
                ))}
                <button className="primary">Save</button>{" "}
                <button
                  type="button"
                  onClick={() => {
                    engine.current?.command({
                      op: "delete_edge",
                      edge_id: edge.id,
                    });
                    close();
                  }}
                >
                  Remove connection
                </button>
              </form>
            )}
          </section>
        </div>
      )}
    </div>
  );
}
function Policy({ edge, box, close }: any) {
  const cfg = box.config,
    policy = cfg.inputs?.[edge.alias] || {};
  const [matching, match] = useState(policy.resolution === "matching");
  return (
    <details>
      <summary>Delivery to {box.name}</summary>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          const f = new FormData(e.currentTarget);
          const config = {
            ...cfg,
            inputs: {
              ...cfg.inputs,
              [edge.alias]: {
                ...policy,
                trigger: f.get("trigger"),
                resolution: f.get("resolution"),
              },
            },
          };
          if (matching)
            config.matching = {
              ...cfg.matching,
              key: f.get("key"),
              ttl_ms: Number(f.get("ttl")),
              max_open: Number(f.get("max")),
            };
          api("boxes/" + box.id, "PATCH", {
            expected_config_rev: box.config_rev,
            config,
          })
            .then(close)
            .catch(warn);
        }}
      >
        <label>
          Trigger behaviour
          <select name="trigger" defaultValue={policy.trigger || "trigger"}>
            <option value="trigger">Trigger</option>
            <option value="reference">Reference</option>
          </select>
        </label>
        <label>
          Input resolution
          <select
            name="resolution"
            value={matching ? "matching" : "latest"}
            onChange={(e) => match(e.target.value === "matching")}
          >
            <option value="latest">Latest</option>
            <option value="matching">Matching</option>
          </select>
        </label>
        {matching && (
          <>
            <label>
              Shared key
              <input
                required
                name="key"
                defaultValue={cfg.matching?.key || "trace_id"}
              />
            </label>
            <label>
              Wait (ms)
              <input
                name="ttl"
                type="number"
                min="1"
                defaultValue={cfg.matching?.ttl_ms || 3600000}
              />
            </label>
            <label>
              Open keys
              <input
                type="number"
                name="max"
                min="1"
                defaultValue={cfg.matching?.max_open || 1024}
              />
            </label>
          </>
        )}
        <button>Save input policy</button>
      </form>
    </details>
  );
}

function ProposalOverlay({ overlay, graph, engine }: any) {
  const [, redraw] = useState(0);
  useEffect(() => {
    const bump = () => redraw((n) => n + 1);
    engine.canvas.addEventListener("worldchange", bump);
    bump();
    return () => engine.canvas.removeEventListener("worldchange", bump);
  }, [engine, overlay]);

  const c = engine.camera;
  const W = 222,
    H = 108;
  const posMap = new Map<string, { x: number; y: number }>();
  for (const b of graph?.boxes || []) {
    const moved = overlay.moved_boxes?.[b.id];
    posMap.set(b.id, {
      x: moved?.pos_x ?? b.pos_x,
      y: moved?.pos_y ?? b.pos_y,
    });
  }
  for (const nb of overlay.added_boxes || []) {
    posMap.set(nb.id, { x: nb.pos_x, y: nb.pos_y });
  }
  const curve = (a: { x: number; y: number }, b: { x: number; y: number }) => {
    const p1 = c.screen({ x: a.x + W, y: a.y + H / 2 });
    const p2 = c.screen({ x: b.x, y: b.y + H / 2 });
    const dx = Math.max(40 * c.z, Math.abs(p2.x - p1.x) * 0.45);
    return `M ${p1.x} ${p1.y} C ${p1.x + dx} ${p1.y}, ${p2.x - dx} ${p2.y}, ${p2.x} ${p2.y}`;
  };
  const removedEdges = (overlay.removed_edges || [])
    .map((id: string) => graph?.edges?.find((e: any) => e.id === id))
    .filter(Boolean);

  return (
    <div className="proposal-overlay" aria-label="Proposed change preview">
      <svg className="proposal-wires" width="100%" height="100%">
        <defs>
          <marker
            id="prop-arrow"
            viewBox="0 0 10 10"
            refX="8"
            refY="5"
            markerWidth="6"
            markerHeight="6"
            orient="auto"
          >
            <path d="M 0 1 L 10 5 L 0 9 z" fill="#eb5629" />
          </marker>
        </defs>
        {removedEdges.map((e: any) => {
          const src = graph.boxes.find((b: any) => b.id === e.source_box_id);
          const dst = graph.boxes.find((b: any) => b.id === e.dest_box_id);
          if (!src || !dst) return null;
          return (
            <path
              key={"rm-" + e.id}
              d={curve({ x: src.pos_x, y: src.pos_y }, { x: dst.pos_x, y: dst.pos_y })}
              className="proposal-wire removed"
            />
          );
        })}
        {(overlay.added_edges || []).map((e: any) => {
          const src = posMap.get(e.source_box_id);
          const dst = posMap.get(e.dest_box_id);
          if (!src || !dst) return null;
          return (
            <path
              key={"add-" + e.id}
              d={curve(src, dst)}
              className="proposal-wire added"
              markerEnd="url(#prop-arrow)"
            />
          );
        })}
      </svg>
      {(overlay.added_boxes || []).map((nb: any) => {
        const p = c.screen({ x: nb.pos_x, y: nb.pos_y });
        return (
          <div
            key={nb.id}
            className="proposal-node"
            style={{
              transform: `translate3d(${p.x}px, ${p.y}px, 0) scale(${c.z})`,
            }}
          >
            <div className="proposal-badge">Proposed</div>
            <strong>{nb.name}</strong>
            {nb.example && <div className="proposal-example">{nb.example}</div>}
            <div className="proposal-file">{nb.output_filename}</div>
          </div>
        );
      })}
    </div>
  );
}
