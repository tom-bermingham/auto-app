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
import "./style.css";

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
function Toast() {
  const [message, set] = useState("");
  useEffect(() => {
    let timer = 0;
    function notice(e: Event) {
      set((e as CustomEvent).detail);
      clearTimeout(timer);
      timer = window.setTimeout(() => set(""), 5000);
    }
    window.addEventListener("notice", notice);
    return () => {
      clearTimeout(timer);
      window.removeEventListener("notice", notice);
    };
  }, []);
  return message ? (
    <button role="alert" className="toast" onClick={() => set("")}>
      {message} <X size={14} />
    </button>
  ) : null;
}
function Login() {
  const status = useResource("auth/status");
  return (
    <main className="public">
      <form
        className="panel"
        onSubmit={(e) => {
          e.preventDefault();
          api(
            "auth/login",
            "POST",
            Object.fromEntries(new FormData(e.currentTarget)),
          )
            .then(() => location.reload())
            .catch(warn);
        }}
      >
        <Brand />
        <h1>Operator sign in</h1>
        {status?.setup_required ? (
          <p>
            Run <code>auto user add admin</code> in your terminal to create the
            first operator.
          </p>
        ) : (
          <>
            <label>
              Username
              <input
                name="username"
                autoComplete="username"
                autoFocus
                required
              />
            </label>
            <label>
              Password
              <input
                name="password"
                type="password"
                autoComplete="current-password"
                required
              />
            </label>
            <button className="primary">
              Sign in <ArrowRight size={16} />
            </button>
          </>
        )}
      </form>
    </main>
  );
}
function Vault({ pid }: { pid: string }) {
  const [rev, set] = useState(0);
  const list = useResource(`secrets?project_id=${pid}`, rev);
  return (
    <>
      <p>Values are encrypted and cannot be read back.</p>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          const form = e.currentTarget;
          api("secrets", "POST", {
            ...Object.fromEntries(new FormData(form)),
            project_id: pid || null,
          })
            .then(() => {
              form.reset();
              set(rev + 1);
            })
            .catch(warn);
        }}
      >
        <label>
          Name
          <input name="name" required placeholder="OPENAI_API_KEY" />
        </label>
        <label>
          Value
          <input type="password" required name="value" autoComplete="off" />
        </label>
        <button className="primary">Save secret</button>
      </form>
      {list?.secrets.map((s: any) => (
        <div className="line" key={s.id}>
          <code>{s.name}</code>
          <small>{s.project_id ? "Project" : "Global"}</small>
          <button
            title="Delete secret"
            onClick={() =>
              confirm(`Remove ${s.name}?`) &&
              api(
                `secrets/${encodeURIComponent(s.name)}${s.project_id ? "?project_id=" + pid : ""}`,
                "DELETE",
              )
                .then(() => set(rev + 1))
                .catch(warn)
            }
          >
            <Trash2 size={15} />
          </button>
        </div>
      ))}
    </>
  );
}
function Diagnostics() {
  const stats = useResource("engine/stats", 0, 1200);
  const [samples, set] = useState<number[]>([]);
  useEffect(() => {
    if (stats) set((s) => [...s.slice(-59), stats.dag_hop_us.p95]);
  }, [stats]);
  return (
    <>
      <small>Dispatch latency · p95 µs</small>
      <svg viewBox="0 0 360 50" style={{ width: "100%" }}>
        <polyline
          fill="none"
          stroke="currentColor"
          points={samples
            .map(
              (v, i) => `${i * 6},${49 - (v * 46) / Math.max(...samples, 1)}`,
            )
            .join(" ")}
        />
      </svg>
      {Object.entries(stats || {}).map(([k, v]) => (
        <div className="line" key={k}>
          <small>{k.replaceAll("_", " ")}</small>
          <code>{JSON.stringify(v)}</code>
        </div>
      ))}
    </>
  );
}
function Events({ pid }: { pid: string }) {
  const data = useResource(`projects/${pid}/events?limit=50`, 0, 1800);
  return (
    <div className="scroll events">
      {data?.events.length ? (
        data.events.map((e: any) => (
          <details key={e.seq}>
            <summary>
              {new Date(e.created_at_ms).toLocaleTimeString()}　{e.event_type}
            </summary>
            <pre>{JSON.stringify(e, null, 2)}</pre>
          </details>
        ))
      ) : (
        <p>Run a box to see activity.</p>
      )}
    </div>
  );
}
function Studio({ session }: { session: any }) {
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
    stats = useResource("engine/stats");
  const box = graph?.boxes.find((b: any) => b.id === selected);
  function open(title: string, data?: any) {
    query("");
    dialog({ title, data });
  }
  function close() {
    dialog(null);
  }
  function choose(id: string) {
    location.hash = id;
    project(id);
    close();
  }
  function created(data: any) {
    reload((n) => n + 1);
    choose(data.project.id);
  }
  function submit(b: any, r?: any) {
    open("Quick run", { b, r });
  }
  useEffect(() => {
    if (!projects) return;
    const change = () => {
      const id = location.hash.slice(1);
      project(
        projects.find((p: any) => p.id === id)?.id || projects[0]?.id || "",
      );
    };
    change();
    window.addEventListener("hashchange", change);
    return () => window.removeEventListener("hashchange", change);
  }, [projects]);
  useEffect(() => {
    let alive = true;
    select("");
    connect(false);
    setGraph(null);
    roster([]);
    measure({});
    if (!pid) return;
    function event(type: string, v: any) {
      if (!alive) return;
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
    api(`projects/${pid}/graph`)
      .then((g) => {
        if (!alive) return;
        setGraph(g);
        engine.current = new SpatialEngine(canvas.current!, g, event);
      })
      .catch(warn);
    return () => {
      alive = false;
      engine.current?.destroy();
      engine.current = null;
    };
  }, [pid]);
  useEffect(() => {
    function key(e: KeyboardEvent) {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        open("Commands");
      }
      if (e.key === "Escape") {
        e.preventDefault();
        if (modal) close();
        else engine.current?.select(null);
      }
      if (modal && !(e.target as HTMLElement)?.closest("[role=dialog]"))
        e.stopImmediatePropagation();
    }
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [modal]);
  const add = (a: any) => {
    const e = engine.current;
    if (!e) return;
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
  const actions: {
    text: string;
    icon: typeof Box;
    run: () => void;
    hint?: string;
  }[] = [];
  const mode = modal?.title;
  if (["Projects", "Commands", "Examples"].includes(mode)) {
    if (mode !== "Examples") {
      actions.push({
        text: "New project",
        icon: Plus,
        run: () => open("New project"),
      });
      for (const p of projects || [])
        actions.push({
          text: p.name,
          icon: Folder,
          hint: p.id === pid ? "Current" : "Project",
          run: () => choose(p.id),
        });
      actions.push({
        text: "Import project",
        icon: Upload,
        run: () => importer.current?.click(),
      });
      if (pid)
        actions.push(
          {
            text: "Rename project",
            icon: Folder,
            run: () => open("Rename project"),
          },
          {
            text: "Delete project",
            icon: Trash2,
            run: () => {
              if (confirm("Archive this project?"))
                api(`projects/${pid}`, "DELETE")
                  .then(() => {
                    location.hash = "";
                    reload((n) => n + 1);
                    close();
                  })
                  .catch(warn);
            },
          },
        );
    }
    for (const t of templates)
      actions.push({
        text: t.name,
        icon: Box,
        hint: "Template",
        run: () =>
          api(`templates/${t.slug}/instantiate`, "POST", {})
            .then(created)
            .catch(warn),
      });
  }
  if (mode === "Commands" || mode === "Add box") {
    if (pid)
      for (const app of apps)
        actions.push({
          text: app.name,
          icon: icons[app.id] || Box,
          hint: "Add box",
          run: () => add(app),
        });
    if (mode === "Commands") {
      actions.push(
        {
          text: "Secret vault",
          icon: KeyRound,
          run: () => open("Secret vault"),
        },
        {
          text: "Engine diagnostics",
          icon: Activity,
          run: () => open("Engine diagnostics"),
        },
      );
      if (pid)
        for (const bundle of [false, true])
          actions.push({
            text: bundle ? "Export bundle" : "Export TOML",
            icon: Download,
            run: () => {
              location.href = `/api/projects/${pid}/export?bundle=${bundle}`;
              close();
            },
          });
      for (const b of graph?.boxes || []) {
        actions.push(
          {
            text: b.name,
            hint: "Inspect",
            icon: Search,
            run: () => {
              engine.current?.select(b.id);
              close();
            },
          },
          {
            text: `Run ${b.name}`,
            icon: Play,
            run: () => {
              close();
              engine.current?.run(b.id);
            },
          },
        );
      }
      if (!session.no_auth_local)
        actions.push({
          text: "Sign out",
          icon: LogOut,
          run: () =>
            api("auth/logout", "POST")
              .then(() => location.reload())
              .catch(warn),
        });
    }
  }
  const filtered = actions.filter((a) => {
    let text = (a.text + " " + (a.hint || "")).toLowerCase();
    return [...search.trim().toLowerCase()].every((ch) => {
      const i = text.indexOf(ch);
      text = text.slice(i + 1);
      return i >= 0;
    });
  });
  const edge =
    mode === "Connection" && graph?.edges.find((e: any) => e.id === modal.data);
  return (
    <>
      <canvas ref={canvas} tabIndex={0} aria-label="Project canvas" />
      <div className="bar top left">
        <Brand />
        <i />
        <button onClick={() => open("Projects")}>
          {graph?.project.name || "Projects"}
          <ChevronDown size={14} />
        </button>
      </div>
      <div className="bar top right">
        <button
          title="Engine diagnostics"
          onClick={() => open("Engine diagnostics")}
        >
          <b className={online ? "live" : ""} />
          <small>{stats?.durability || "Offline"}</small>
          <span className="metrics">
            {online
              ? `${((metrics.dispatch_p95_us || 0) / 1000).toFixed(2)} ms  ·  ${metrics.active_workers || 0} workers  ·  WAL ${((metrics.wal_kb || 0) / 1024).toFixed(1)} MB`
              : "Connecting"}
          </span>
        </button>
        {peers.length > 1 && (
          <small title={peers.map((p) => p.handle).join(", ")}>
            {peers.length} peers
          </small>
        )}
        <i />
        <button title="Commands" onClick={() => open("Commands")}>
          <Search size={15} />
          <kbd>⌘ K</kbd>
        </button>
      </div>
      {session.restored_paused && (
        <div className="paused">Restored · execution paused</div>
      )}
      {projects && !pid && (
        <div className="panel empty">
          <Brand />
          <h1>Create a project</h1>
          <p>Start from a blank canvas or use an example flow.</p>
          <button className="primary" onClick={() => open("New project")}>
            New project
          </button>{" "}
          <button onClick={() => open("Examples")}>Examples</button>
        </div>
      )}
      {graph && !graph.boxes.length && (
        <button className="empty" onClick={() => open("Add box")}>
          <Plus size={16} /> Add your first box
        </button>
      )}
      {pid && (
        <>
          <div className="bar bottom left">
            <button onClick={() => toggle(!tail)}>
              <Terminal size={16} /> Activity <ChevronDown size={13} />
            </button>
          </div>
          {tail && (
            <div className="panel tail">
              <Events pid={pid} />
            </div>
          )}
          <div className="bar bottom center">
            <button
              className="primary"
              onClick={() => open("Add box")}
              disabled={!online}
            >
              <Plus size={16} /> Add box
            </button>
            <button title="Examples" onClick={() => open("Examples")}>
              <Box size={17} />
            </button>
            <button title="Secret vault" onClick={() => open("Secret vault")}>
              <KeyRound size={16} />
            </button>
            <i />
            <button
              title="Undo"
              onClick={() => engine.current?.command({ op: "undo" })}
            >
              <Undo2 size={16} />
            </button>
            <button
              title="Redo"
              onClick={() => engine.current?.command({ op: "redo" })}
            >
              <Redo2 size={16} />
            </button>
          </div>
          <div className="bar bottom right">
            <button title="Zoom out" onClick={() => engine.current?.zoom(0.8)}>
              <Minus size={16} />
            </button>
            <button title="Fit graph" onClick={() => engine.current?.fit()}>
              <Maximize size={15} />
            </button>
            <button title="Zoom in" onClick={() => engine.current?.zoom(1.25)}>
              <Plus size={16} />
            </button>
          </div>
        </>
      )}
      {box && (
        <Inspector
          key={selected}
          box={box}
          state={graph.box_states[selected]}
          stream={stream}
          engine={engine.current}
          close={() => engine.current?.select(null)}
          app={apps.find((a: any) => a.id === box.app_id)}
          open={submit}
          view={(f: any) => open("File preview", f)}
        />
      )}
      <input
        ref={importer}
        hidden
        type="file"
        accept=".toml,.zst"
        onChange={(e) => {
          const f = e.target.files?.[0];
          if (f) api("projects/import", "POST", f).then(created).catch(warn);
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
              "panel dialog " + (mode === "File preview" ? "wide" : "")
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
            {actions.length > 0 && (
              <>
                <input
                  autoFocus
                  placeholder="Search commands…"
                  aria-label="Search commands"
                  value={search}
                  onChange={(e) => query(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") filtered[0]?.run();
                  }}
                />
                {filtered.map(({ text, icon: Icon, hint, run }, i) => (
                  <button className="row" key={i} onClick={run}>
                    <Icon size={17} />
                    <span>{text}</span>
                    <small>{hint}</small>
                  </button>
                ))}
                {!filtered.length && <p>No matches</p>}
              </>
            )}
            {(mode === "New project" || mode === "Rename project") && (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  const rename = mode === "Rename project";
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
            {mode === "Engine diagnostics" && <Diagnostics />}
            {mode === "Secret vault" && <Vault pid={pid} />}
            {edge && (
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
    </>
  );
}
function App() {
  const [session, set] = useState<any>();
  useEffect(() => {
    api("auth/me")
      .then(set)
      .catch(() => set(null));
  }, []);
  return session === undefined ? null : session ? (
    <Studio session={session} />
  ) : (
    <Login />
  );
}
const token = location.pathname.match(/^\/f\/([^/]+)$/)?.[1];
createRoot(document.getElementById("root")!).render(
  <>
    {token ? <PublicPage token={token} /> : <App />}
    <Toast />
  </>,
);
