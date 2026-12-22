import { useEffect, useRef, useState, type PointerEvent } from "react";
import {
  ScanSearch,
  X,
  Move,
  Clock3,
  ArrowUpRight,
  Check,
  ArrowLeft,
  Blocks,
  CircleDot,
  ListChecks,
  MessageCircle,
  Pin,
  SlidersHorizontal,
  Copy,
  ChevronRight,
  ChevronLeft,
} from "lucide-react";
import { api, stream, useResource, warn } from "./hud/client";
import { LiveTurn, Turn, type Live } from "./Chat";
import { localZone } from "./Clock";
import { Review } from "./History";
import "./views.css";
import { Dial } from "./Instruments";

const root = (pid: string) => "v2/projects/" + encodeURIComponent(pid);
const str = (v: any) =>
  v == null ? "—" : typeof v === "object" ? JSON.stringify(v) : String(v);
const field = (o: any, k: string) =>
  Object.hasOwn(o || {}, k) ? o[k] : undefined;
const time = (ms: number) =>
  new Date(ms).toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
const who = (s: any) =>
  String(s?.role || s?.user?.role || "operator").toLowerCase();
const ask = (detail: any) =>
  window.dispatchEvent(new CustomEvent("auto-ask", { detail }));
const table = { kind: "table" };

function useProjection(
  pid: string,
  d: any,
  at: string,
  selection: any,
  page: number,
) {
  const [data, show] = useState<any>();
  const signature = JSON.stringify({
    definition: d,
    at: at || undefined,
    time: (at && new URLSearchParams(location.search).get("time")) || undefined,
    selection,
    limit: 50,
    offset: page * 50,
  });
  useEffect(() => {
    if (!pid || !d) return;
    let valid = true,
      timer = 0;
    const load = () =>
      api(root(pid) + "/inspect", "POST", JSON.parse(signature))
        .then((value) => {
          if (valid) show({ signature, pid, value });
        })
        .catch((e) => {
          if (valid)
            show({
              signature,
              pid,
              value: { unavailable: e.message, rows: [] },
            });
        })
        .finally(() => {
          if (valid && !at && !d.freeze) timer = window.setTimeout(load, 4500);
        });
    load();
    return () => {
      valid = false;
      clearTimeout(timer);
    };
  }, [pid, signature]);
  return data?.signature === signature && data.pid === pid
    ? data.value
    : undefined;
}

function Trend({ points }: any) {
  const ys = points.map((p: any) => (p == null || p === "" ? NaN : Number(p)));
  const valid = ys.filter(Number.isFinite);
  if (!valid.length) return <small>Unavailable · No numeric readings</small>;
  const lo = Math.min(...valid),
    range = Math.max(...valid) - lo;
  let start = true;
  const path = ys
    .map((y: number, i: number) => {
      if (!Number.isFinite(y)) {
        start = true;
        return "";
      }
      const d =
        (start ? "M" : "L") +
        (4 + (i * 272) / Math.max(1, ys.length - 1)) +
        " " +
        (range ? 65 - (60 * (y - lo)) / range : 35);
      start = false;
      return d;
    })
    .join(" ");
  return (
    <svg
      viewBox="0 0 280 74"
      width="100%"
      role="img"
      aria-label={"Trend " + points.map(str).join(", ")}
    >
      <path d={path} fill="none" stroke="currentColor" strokeWidth="1.4" />
      {ys.map((y: number, i: number) =>
        Number.isFinite(y) ? (
          <circle
            key={i}
            cx={4 + (i * 272) / Math.max(1, ys.length - 1)}
            cy={range ? 65 - (60 * (y - lo)) / range : 35}
            r="2.7"
            fill={i === ys.length - 1 ? "#dc512a" : "#34668a"}
          />
        ) : null,
      )}
    </svg>
  );
}

function Action({ pid, item, locked, onReview }: any) {
  const [fields, update] = useState("{}");
  async function act() {
    if (locked) return;
    try {
      const snap = await api(root(pid) + "/snapshot");
      const box = snap.boxes.find((b: any) => b.id === item.box);
      const waiting = snap.executions.find(
        (e: any) => e.box_id === item.box && e.state === "waiting_human",
      );
      if (!box) throw new Error("This box was removed");
      if (item.action === "run") {
        await api(root(pid) + "/boxes/" + item.box + "/runs", "POST", {});
        warn("Running " + box.name);
      } else if (!waiting) warn("Nothing is waiting for you here.");
      else if (item.action === "review") onReview(waiting);
      else {
        await api(root(pid) + "/executions/" + waiting.id + "/submit", "POST", {
          values: JSON.parse(fields),
        });
        warn("Submitted");
      }
    } catch (e) {
      warn(e);
    }
  }
  return (
    <div>
      {item.action === "submit" && (
        <textarea
          aria-label="Form fields as JSON"
          value={fields}
          disabled={locked}
          onChange={(e) => update(e.target.value)}
        />
      )}
      <button disabled={locked} className="v-primary" onClick={act}>
        {item.label ||
          (
            {
              review: "Review changes",
              submit: "Submit form",
              run: "Run selected tool",
            } as any
          )[item.action]}
        <ArrowUpRight size={16} />
      </button>
    </div>
  );
}

function Readout({
  pid,
  d,
  at,
  locked,
  scope = ask,
  inspect,
  edit,
  tune = false,
  onReview,
  mini = false,
}: any) {
  const [selection, select] = useState<any>({}),
    [page, move] = useState(0),
    [sort, order] = useState<any>(),
    [detail, open] = useState<any>(),
    [review, see] = useState<any>();
  const data = useProjection(pid, d, at, selection, page);
  const history = Boolean(at || d.freeze);
  const busy = locked || history;
  const signature = JSON.stringify(d);
  useEffect(() => {
    move(0);
    select({});
    open(null);
    see(null);
  }, [signature, at]);
  if (!data) return <small aria-live="polite">Reading…</small>;
  const fields: string[] = data.fields || [],
    rows: any[] = data.rows || [];
  const highlight = new Set(
    rows.filter((r: any, i: number) => data.highlighted?.[i]),
  );
  const linked = (r: any) =>
    d.row_key ? str(field(r, d.row_key)) : JSON.stringify(r);
  const chosen = (detail?.part?.rows || rows).find(
    (r: any) => linked(r) === detail?.key,
  );
  const aggregate = data;
  function choose(k: string, v: any) {
    const next = { ...selection };
    if (field(next, k) === v) delete next[k];
    else Object.defineProperty(next, k, { value: v, enumerable: true });
    move(0);
    select(next);
    open(null);
  }
  const context = (r: any) => ({
    box_id: detail?.part?.box || data.box,
    file_id: detail?.part?.file_id || data.file_id,
    row_key: d.row_key ? linked(r) : String(rows.indexOf(r) + 1 + 50 * page),
    at: data.source_cursor,
  });
  function node(n: any, i: number): any {
    const data = aggregate.parts?.[i] || aggregate;
    const rows: any[] = data.rows || [],
      fields: string[] = data.fields || [];
    const highlight = new Set(
      rows.filter((r: any, j: number) => data.highlighted?.[j]),
    );
    if (data.unavailable && aggregate.parts)
      return (
        <p key={i} className="v-error">
          {n.label || "Reading"} · {data.unavailable}
        </p>
      );
    const k = n.field || n.group_by,
      label = n.label || k;
    if (n.kind === "group")
      return (
        <div
          key={i}
          className={"v-group " + (n.layout === "grid" ? "v-grid" : "")}
        >
          {n.items.map(node)}
        </div>
      );
    if (n.kind === "highlight") return null;
    if (n.kind === "action")
      return (
        <Action
          key={i}
          pid={pid}
          item={n}
          locked={busy || data.unavailable}
          onReview={onReview || see}
        />
      );
    if (data.unavailable && n.kind !== "table" && n.format !== "image")
      return null;
    if (n.kind === "filter" || n.kind === "chart") {
      if (n.format === "line")
        return (
          <div key={i}>
            <small>{label}</small>
            <Trend points={field(data.trends, k) || data.trend || []} />
          </div>
        );
      const groups = Object.entries(field(data.groups, k) || {}) as [
        string,
        number,
      ][];
      const max = Math.max(1, ...groups.map((g) => g[1]));
      return (
        <div
          key={i}
          className={"v-bars " + (n.kind === "filter" ? "v-filter" : "")}
        >
          <small>{label}</small>
          {groups.map(([value, total]) => (
            <button
              key={value}
              aria-pressed={field(selection, n.select || k) === value}
              onClick={() => choose(n.select || k, value)}
            >
              <span>{value || "Empty"}</span>
              <i>
                <b style={{ width: (total / max) * 100 + "%" }} />
              </i>
              {total}
            </button>
          ))}
        </div>
      );
    }
    if (n.kind === "text") {
      const value = k ? field(rows[0], k) : (n.value ?? data.count);
      const trend = field(data.trends, k) || data.trend || [];
      if (
        n.format === "image" &&
        data.file_id &&
        /\.(png|webp|jpe?g|gif)$/i.test(data.file || "")
      )
        return (
          <img
            key={i}
            src={"/api/v2/projects/" + pid + "/files/" + data.file_id}
            alt={n.label || data.file}
            loading="lazy"
            style={{ maxWidth: "100%" }}
          />
        );
      return (
        <div key={i} className="v-reading">
          <small>{label || "Records"}</small>
          <strong>
            {str(value)} <span>{n.unit}</span>
          </strong>
          {n.format === "gauge" && (
            <Dial
              unit={n.unit || "−"}
              value={typeof value === "number" ? value : undefined}
              max={100}
              caption={typeof value === "number" ? n.unit || "" : "No value"}
            />
          )}
          {n.format === "changes" && (
            <small>
              Previously {trend.length > 1 ? str(trend.at(-2)) : "unavailable"}
            </small>
          )}
          {n.format === "line" && <Trend points={trend} />}
        </div>
      );
    }
    if (n.kind !== "table") return null;
    const cols: string[] = n.columns || fields;
    const list = sort
      ? [...rows].sort(
          (a, b) =>
            str(field(a, sort.k)).localeCompare(
              str(field(b, sort.k)),
              undefined,
              { numeric: true },
            ) * sort.dir,
        )
      : rows;
    return (
      <div key={i}>
        {n.label && <h3>{n.label}</h3>}
        {data.warning && <p>{data.warning}</p>}
        {n.freeze && (
          <small>Saved at {new Date(data.time).toLocaleString()}</small>
        )}
        <div className="v-overflow">
          <table>
            <thead>
              <tr>
                {cols.map((c) => (
                  <th key={c}>
                    <button
                      title="Sort this page"
                      onClick={() =>
                        order({ k: c, dir: sort?.k === c ? -sort.dir : 1 })
                      }
                    >
                      {c}
                      {sort?.k === c ? (sort.dir === 1 ? " ↑" : " ↓") : ""}
                    </button>
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {list.map((r, ri) => (
                <tr
                  key={ri}
                  className={highlight.has(r) ? "v-soon" : ""}
                  aria-selected={
                    !!n.select &&
                    selection[n.select] ===
                      field(r, n.select_field || n.row_key || d.row_key || k)
                  }
                  onClick={(e) => {
                    e.stopPropagation();
                    if (n.select)
                      choose(
                        n.select,
                        field(r, n.select_field || n.row_key || d.row_key || k),
                      );
                    else open({ key: linked(r), part: data });
                  }}
                >
                  {cols.map((c, ci) => (
                    <td key={c}>
                      <button
                        title={str(field(r, c))}
                        onClick={(e) => {
                          e.stopPropagation();
                          if (n.select)
                            choose(
                              n.select,
                              field(
                                r,
                                n.select_field || n.row_key || d.row_key || k,
                              ),
                            );
                          else open({ key: linked(r), part: data });
                        }}
                      >
                        {ci === 0 && highlight.has(r) && (
                          <span>Due soon · </span>
                        )}
                        {str(field(r, c))}
                      </button>
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {data.count > 50 && (
          <div className="v-line">
            <button
              aria-label="Previous page"
              disabled={!page}
              onClick={() => move(page - 1)}
            >
              <ChevronLeft size={14} />
            </button>{" "}
            {page + 1} / {Math.ceil(data.count / 50)}{" "}
            <button
              aria-label="Next page"
              disabled={(page + 1) * 50 >= data.count}
              onClick={() => move(page + 1)}
            >
              <ChevronRight size={14} />
            </button>
          </div>
        )}
      </div>
    );
  }
  return (
    <div className={"v-body" + (d.layout === "grid" ? " multi-layout" : "")}>
      {edit && tune && (
        <div className="v-options">
          {data.files?.length > 0 && (
            <select
              aria-label="Source file"
              value={data.file || ""}
              onChange={(e) =>
                edit({
                  file: e.target.value,
                  row_id: undefined,
                  row_key: undefined,
                  items: [table],
                })
              }
            >
              {data.files.map((f: any) => (
                <option value={f.name} key={f.id || f.name}>
                  {f.name}
                </option>
              ))}
            </select>
          )}
          {fields.length > 0 && (
            <>
              {d.items.some((n: any) => n.kind === "text" && n.field) && (
                <select
                  aria-label="Instrument display"
                  value={
                    d.items.find((n: any) => n.kind === "text" && n.field)
                      ?.format || "number"
                  }
                  onChange={(e) =>
                    edit({
                      items: d.items.map((n: any) =>
                        n.kind === "text" && n.field
                          ? { ...n, format: e.target.value }
                          : n,
                      ),
                    })
                  }
                >
                  {["line", "number", "changes", "gauge"].map((t) => (
                    <option key={t} value={t}>
                      {t}
                    </option>
                  ))}
                </select>
              )}
              <select
                aria-label="Group by"
                value={
                  d.items.find((n: any) => n.kind === "chart")?.field || ""
                }
                onChange={(e) =>
                  edit({
                    items: [
                      ...(e.target.value
                        ? [{ kind: "chart", field: e.target.value }]
                        : []),
                      ...d.items.filter((n: any) => n.kind !== "chart"),
                    ],
                  })
                }
              >
                <option value="">Group by</option>
                {fields.map((f) => (
                  <option key={f}>{f}</option>
                ))}
              </select>
              <select
                aria-label="Row key"
                value={d.row_key || ""}
                onChange={(e) =>
                  edit({
                    row_key: e.target.value || undefined,
                    row_id: undefined,
                  })
                }
              >
                <option value="">Row key</option>
                {fields.map((f) => (
                  <option key={f}>{f}</option>
                ))}
              </select>
              <select
                aria-label="Highlight expiring within three days"
                value={
                  d.items.find((n: any) => n.kind === "highlight")?.field || ""
                }
                onChange={(e) =>
                  edit({
                    items: [
                      ...d.items.filter((n: any) => n.kind !== "highlight"),
                      ...(e.target.value
                        ? [
                            {
                              kind: "highlight",
                              field: e.target.value,
                              days: 3,
                            },
                          ]
                        : []),
                    ],
                  })
                }
              >
                <option value="">Due in 3 days</option>
                {fields.map((f) => (
                  <option key={f}>{f}</option>
                ))}
              </select>
            </>
          )}
          {data.source_cursor && (
            <button
              onClick={() =>
                edit({
                  freeze: d.freeze ? undefined : data.source_cursor,
                  time: d.freeze ? undefined : data.source_time,
                })
              }
            >
              {d.freeze ? "Follow" : "Freeze"}
            </button>
          )}
        </div>
      )}
      {edit &&
        !data.unavailable &&
        d.items?.some((i: any) => i.kind === "table") && (
        <FilterRows d={d} edit={edit} data={data} pid={pid} at={at} />
      )}
      {data.unavailable && !data.parts && (
        <p className="v-none">
          {data.unavailable === "No current output"
            ? "Nothing here yet. Run this tool to see its data."
            : data.unavailable}
        </p>
      )}
      {!mini && data.total != null && (
        <div className="v-meta">
          {data.authored
            ? data.file
              ? "File · " + data.file
              : "Authored table"
            : data.file}{" "}
          · {data.count} of {data.total}{" "}
          {Object.keys(selection).length > 0 && (
            <button
              onClick={() => {
                select({});
                move(0);
              }}
            >
              Clear filter
            </button>
          )}
        </div>
      )}
      {d.freeze && (
        <small>
          Frozen ·{" "}
          {d.time ? new Date(d.time).toLocaleString() : "Saved reading"}
        </small>
      )}
      <div className={d.layout === "grid" ? "v-group v-grid" : "v-stack"}>
        {d.items.map(node)}
      </div>
      {chosen && (
        <div className="v-detail">
          <div className="v-line">
            <button onClick={() => open(null)}>
              <ArrowLeft size={15} /> Rows
            </button>
            <button
              className="v-primary"
              onClick={() => scope(context(chosen))}
            >
              Ask AUTO
            </button>
          </div>
          {Object.entries(chosen).map(([key, v]) => (
            <div key={key}>
              <small>{key}</small>
              <div>{str(v)}</div>
              {inspect && (
                <button
                  onClick={() =>
                    inspect({
                      field: key,
                      row_id: d.row_key ? linked(chosen) : undefined,
                      source: chosen,
                    })
                  }
                >
                  <ArrowUpRight size={16} /> Lift field
                </button>
              )}
            </div>
          ))}
        </div>
      )}
      {review && !busy && (
        <Review pid={pid} run={review} close={() => see(null)} />
      )}
    </div>
  );
}

function Pinned({ view, engine, open, pid, at, locked }: any) {
  const el = useRef<HTMLDivElement>(null);
  const d = view.definition;
  useEffect(() => {
    const ref = el.current,
      cam = engine?.camera;
    if (!ref || !cam) return;
    const follow = () => {
      const p = cam.screen({ x: d.x || 0, y: d.y || 0 });
      ref.style.transform =
        "translate(" + p.x + "px," + p.y + "px) scale(" + cam.z + ")";
    };
    follow();
    let frame = 0;
    const draw = () => {
      follow();
      frame = requestAnimationFrame(draw);
    };
    const start = () => {
      cancelAnimationFrame(frame);
      draw();
      clearTimeout(timer);
      timer = window.setTimeout(() => cancelAnimationFrame(frame), 1500);
    };
    let timer = 0;
    const events = ["wheel", "pointermove", "resize", "keydown", "click"];
    events.forEach((k) => window.addEventListener(k, start, { passive: true }));
    return () => {
      cancelAnimationFrame(frame);
      clearTimeout(timer);
      events.forEach((k) => window.removeEventListener(k, start));
    };
  }, [engine, d.x, d.y]);
  return (
    <div className="v-ui v-pin" style={{ width: d.width }} ref={el}>
      <button onClick={() => open(view)}>
        {view.name} <ArrowUpRight size={14} />
      </button>
      <Readout d={d} pid={pid} at={at} locked={locked} mini />
    </div>
  );
}

export function Views({
  pid,
  graph,
  session,
  at,
  selected,
  engine,
  viewId,
  focusView,
}: any) {
  const [tick, refresh] = useState(0);
  const library = useResource(
    pid
      ? root(pid) + "/views" + (at ? "?at=" + encodeURIComponent(at) : "")
      : "",
    tick,
    at ? 0 : 4500,
  );
  const views = library?.views || [],
    boxes = graph?.boxes || [],
    edges = graph?.edges || [];
  const [shown, list] = useState(false),
    focus = viewId,
    open = focusView,
    [d, set] = useState<any>(),
    [name, rename] = useState(""),
    [base, record] = useState<any>(),
    [raw, code] = useState(""),
    [tune, adjust] = useState(false),
    [left, place] = useState(() => ({
      x: Math.max(24, innerWidth / 2 - 210),
      y: Math.max(104, innerHeight * 0.23),
    }));
  const role = library?.role || who(session),
    locked = !!at || role === "viewer";
  const loaded = useRef(""),
    drag = useRef<any>(undefined);
  const change = (v: any) => set((prev: any) => ({ ...prev, ...v }));
  const close = () => {
    if (focus) open("");
    list(false);
    set(null);
    code("");
  };
  const current = views.find((v: any) => v.id === focus);
  function lens(data?: any) {
    const box = data?.box || data?.box_id || selected || boxes[0]?.id;
    if (!box) return warn("Add a tool before inspecting data.");
    close();
    record(null);
    rename("");
    set(
      data?.edge
        ? { edge: data.edge, items: [table] }
        : { box, items: [table] },
    );
  }
  function lift(v: any) {
    close();
    record(v);
    rename(v.name);
    set(v.definition);
  }
  useEffect(() => {
    list(false);
    set(null);
    loaded.current = "";
  }, [pid]);
  useEffect(() => {
    if (!library || !pid || loaded.current === pid) return;
    loaded.current = pid;
    const landing = views.find((v: any) => v.definition.default_role === role);
    if (landing && !at && !focus) open(landing.id);
  }, [library, pid]);
  useEffect(() => {
    const action = (e: Event) => lens((e as CustomEvent).detail);
    const view = (e: Event) => {
      close();
      open((e as CustomEvent).detail.id);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("auto-lens", action);
    window.addEventListener("auto-view", view);
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("auto-lens", action);
      window.removeEventListener("auto-view", view);
      window.removeEventListener("keydown", key);
    };
  });
  function save(pin: boolean) {
    const c = engine?.camera?.world(left) || left;
    const def = { ...d, pinned: pin, x: c.x, y: c.y };
    if (locked) return;
    const title =
      name.trim() || boxes.find((b: any) => b.id === d.box)?.name || "My view";
    api(root(pid) + "/views", "POST", {
      id: base?.id,
      name: title,
      expected_revision: base?.revision,
      definition: def,
      expected_head: library?.head,
    })
      .then((v) => {
        refresh(tick + 1);
        close();
        if (!pin) open(v.id);
        warn(pin ? "Pinned to canvas" : "View saved");
      })
      .catch(warn);
  }
  function move(e: PointerEvent, stop = false) {
    if (!drag.current) return;
    const p = {
      x: Math.min(innerWidth - 220, Math.max(0, e.clientX - drag.current.x)),
      y: Math.min(innerHeight - 134, Math.max(0, e.clientY - drag.current.y)),
    };
    place(p);
    if (!stop) return;
    drag.current = undefined;
    const cam = engine?.camera;
    if (cam && engine?.space) {
      const hit = engine.space.hit(
        cam.world({ x: e.clientX, y: e.clientY }),
        8 / cam.z,
      );
      if (boxes.some((b: any) => b.id === hit?.id))
        change({ box: hit?.id, edge: undefined, file: undefined });
      if (edges.some((b: any) => b.id === hit?.id))
        change({ edge: hit?.id, box: undefined, file: undefined });
    }
  }
  if (!pid || !graph) return null;
  return (
    <>
      <div className="v-ui v-tools">
        <button title="Inspect a file or wire" onClick={() => lens()}>
          <ScanSearch size={17} />
        </button>
        <button onClick={() => list(!shown)}>
          Views{views.length ? " · " + views.length : ""}
        </button>
        {shown && (
          <section className="v-menu">
            {views.map((v: any) => (
              <button
                key={v.id}
                onClick={() => {
                  close();
                  open(v.id);
                }}
              >
                {v.name}
                <ChevronRight size={14} />
              </button>
            ))}
            <button onClick={() => lens()}>New view</button>
          </section>
        )}
      </div>
      {views
        .filter((v: any) => v.definition.pinned)
        .map((v: any) => (
          <Pinned
            key={v.id}
            view={v}
            pid={pid}
            at={at}
            locked={locked}
            engine={engine}
            open={lift}
          />
        ))}
      {focus && (
        <section className="v-ui v-focus">
          <div className="v-line">
            <button onClick={close}>
              <ArrowLeft size={16} />
              Canvas
            </button>
            <div style={{ marginLeft: "auto" }}>
              {at ? "Read only · " + new Date(graph.time).toLocaleString() : ""}
            </div>
            {current && (
              <button onClick={() => lift(current)}>
                <SlidersHorizontal size={16} />
                Adjust
              </button>
            )}
          </div>
          <h1>{current?.name || "View"}</h1>
          {current ? (
            <Readout
              pid={pid}
              at={at}
              locked={locked}
              d={current.definition}
              scope={(detail: any) => {
                close();
                ask(detail);
              }}
            />
          ) : library ? (
            "This view is unavailable at the selected time."
          ) : (
            "Reading…"
          )}
        </section>
      )}
      {d && (
        <section className="v-ui v-lens" style={{ left: left.x, top: left.y }}>
          <div className="v-line">
            <button
              style={{ cursor: "grab", touchAction: "none" }}
              title="Drag onto a tool or wire"
              onPointerDown={(e) => {
                drag.current = { x: e.clientX - left.x, y: e.clientY - left.y };
                e.currentTarget.setPointerCapture(e.pointerId);
              }}
              onPointerMove={(e) => move(e)}
              onPointerUp={(e) => move(e, true)}
              onPointerCancel={() => (drag.current = undefined)}
            >
              <Move size={16} />
              View
            </button>
            <select
              aria-label="Inspection source"
              style={{ flex: 1, minWidth: 60 }}
              value={d.edge ? "edge:" + d.edge : d.box}
              onChange={(e) => {
                const [kind, id] = e.target.value.split(":");
                change({
                  edge: id || undefined,
                  box: id ? undefined : kind,
                  source: undefined,
                  file: undefined,
                });
              }}
            >
              {boxes.map((b: any) => (
                <option key={b.id} value={b.id}>
                  {b.name}
                </option>
              ))}
              {edges.map((e: any) => (
                <option value={"edge:" + e.id} key={e.id}>
                  Wire · {e.alias}
                </option>
              ))}
            </select>
            <button
              title="Adjust"
              aria-expanded={tune}
              onClick={() => {
                adjust(!tune);
                code("");
              }}
            >
              <SlidersHorizontal size={16} />
            </button>
            <button aria-label="Close view" onClick={close}>
              <X size={16} />
            </button>
          </div>
          {raw ? (
            <>
              <textarea
                aria-label="View definition"
                rows={12}
                value={raw}
                onChange={(e) => code(e.target.value)}
              />
              <button
                onClick={() => {
                  try {
                    const value = JSON.parse(raw);
                    if (!Array.isArray(value.items))
                      throw Error("Items are required");
                    api(root(pid) + "/inspect", "POST", {
                      definition: value,
                      at: at || undefined,
                    })
                      .then(() => {
                        set(value);
                        code("");
                      })
                      .catch(warn);
                  } catch (e) {
                    warn(e);
                  }
                }}
              >
                Preview
              </button>
            </>
          ) : (
            <>
              {tune && (
                <ExtraSource
                  pid={pid}
                  d={d}
                  change={change}
                  at={at}
                  boxes={boxes}
                />
              )}
              <Readout
                tune={tune}
                d={d}
                pid={pid}
                locked={locked}
                at={at}
                edit={change}
                inspect={({ field, row_id, source }: any) => {
                  const key =
                    d.row_key ||
                    ["id", "row_key", "key", "station", "name"].find((k) =>
                      fieldExists(source, k),
                    );
                  change({
                    row_key: key,
                    row_id: key ? row_id || str(source[key]) : undefined,
                    items: [{ kind: "text", field, format: "line" }],
                  });
                  rename(field);
                }}
              />
            </>
          )}
          {d.row_id && (
            <button
              onClick={() => change({ row_id: undefined, items: [table] })}
            >
              All rows
            </button>
          )}
          {!locked && !raw && (
            <>
              {tune && <div className="v-options">
                <select
                  aria-label="Attach action"
                  value=""
                  onChange={(e) => {
                    const [action, box] = e.target.value.split(":");
                    if (box)
                      change({
                        items: [
                          ...d.items,
                          {
                            kind: "action",
                            box,
                            action,
                            label:
                              (action === "run"
                                ? "Run "
                                : action === "review"
                                  ? "Review · "
                                  : "Submit · ") +
                              boxes.find((b: any) => b.id === box)?.name,
                          },
                        ],
                      });
                  }}
                >
                  <option value="">+ Action</option>
                  {boxes
                    .filter((b: any) => b.app_id === "input_form")
                    .map((b: any) => {
                      const review = b.config?.review;
                      return (
                        <option
                          key={b.id}
                          value={(review ? "review:" : "submit:") + b.id}
                        >
                          {review ? "Review · " : "Submit · "}
                          {b.name}
                        </option>
                      );
                    })}
                  {boxes.map((b: any) => (
                    <option key={"run" + b.id} value={"run:" + b.id}>
                      Run {b.name}
                    </option>
                  ))}
                </select>
                {d.items.map(
                  (n: any, i: number) =>
                    n.kind === "action" && (
                      <button
                        key={i}
                        onClick={() =>
                          change({
                            items: d.items.filter(
                              (_: any, j: number) => i !== j,
                            ),
                          })
                        }
                      >
                        <X size={13} /> {n.label || n.action}
                      </button>
                    ),
                )}
                <select
                  aria-label="Pinned width"
                  value={d.width || 340}
                  onChange={(e) => change({ width: Number(e.target.value) })}
                >
                  {[240, 340, 460, 600].map((width) => (
                    <option key={width} value={width}>
                      {width} px
                    </option>
                  ))}
                </select>
                <label>
                  <input
                    type="checkbox"
                    checked={d.default_role === "viewer"}
                    onChange={(e) =>
                      change({
                        default_role: e.target.checked ? "viewer" : undefined,
                      })
                    }
                  />{" "}
                  Viewer default
                </label>
                <button onClick={() => code(JSON.stringify(d, null, 2))}>
                  Edit definition
                </button>
              </div>}
              <div className="v-line v-save">
                <input
                  aria-label="View name"
                  placeholder="Name this view to keep it"
                  style={{ minWidth: "48px", flex: 1 }}
                  value={name}
                  onChange={(e) => rename(e.target.value)}
                />
                {base && (
                  <button
                    title="Duplicate"
                    onClick={() => {
                      record(null);
                      rename(name + " copy");
                    }}
                  >
                    <Copy size={14} />
                  </button>
                )}
                <button
                  title="Pin at current position"
                  onClick={() => save(true)}
                >
                  <Pin size={15} /> Pin
                </button>
                <button className="v-primary" onClick={() => save(false)}>
                  {base ? "Update" : "Save"}
                </button>
              </div>
            </>
          )}
        </section>
      )}
    </>
  );
}
function fieldExists(row: any, key: string) {
  return Object.hasOwn(row, key) && row[key] != null;
}

export function Mobile({ session }: any) {
  const projects = useResource("v2/projects")?.projects;
  const [id, pick] = useState(
    location.pathname.split("/")[2] ||
      new URLSearchParams(location.search).get("project") ||
      "",
  );
  const pid =
    projects?.find((v: any) => v.id === id || v.slug === id)?.id ||
    (!id ? projects?.[0]?.id : undefined);
  const role = who(session);
  const [tick, refresh] = useState(0),
    [at, seek] = useState(new URLSearchParams(location.search).get("at") || ""),
    [tab, page] = useState(0),
    [choice, focus] = useState(location.pathname.split("/")[4] || ""),
    [pending, review] = useState<any>();
  const [selection, scope] = useState<any>({}),
    [question, type] = useState(""),
    [turns, record] = useState<any[]>([]),
    [live, show] = useState<Live | null>(null),
    [thread, setThread] = useState("");
  const halt = useRef<AbortController | null>(null);
  const graph = useResource(
    pid
      ? root(pid) +
          "/snapshot" +
          (at
            ? "?at=" +
              encodeURIComponent(at) +
              (new URLSearchParams(location.search).get("time")
                ? "&time=" +
                  encodeURIComponent(
                    new URLSearchParams(location.search).get("time")!,
                  )
                : "")
            : "")
      : "",
    tick,
    at ? 0 : 7000,
  );
  const timeline = useResource(
    pid && tab === 2 ? root(pid) + "/history" : "",
    tick,
    7000,
  );
  const acl = useResource(pid ? root(pid) + "/views" : "", tick);
  const currentRole =
    acl?.role || projects?.find((p: any) => p.id === pid)?.role || role;
  const view = choice
    ? graph?.views.find((v: any) => v.id === choice)
    : graph?.views.find(
        (v: any) => v.definition.default_role === currentRole,
      ) || graph?.views[0];
  const currentBox = graph?.boxes.find((b: any) => "box:" + b.id === choice);
  const title = (id: string) =>
    graph?.boxes.find((b: any) => b.id === id)?.name || id;
  const queue =
    graph?.executions.filter((e: any) => e.state === "waiting_human") || [];
  const tabs = ["Views", "Ask", "History", "Review"],
    icons = [Blocks, MessageCircle, Clock3, ListChecks];
  const threadEpoch = useRef(0);
  useEffect(() => {
    threadEpoch.current++;
    halt.current?.abort();
    setThread("");
    record([]);
    show(null);
    scope({});
    type("");
    review(null);
  }, [pid, at]);
  const fromLink = useRef(false);
  useEffect(() => {
    if (!graph || fromLink.current) return;
    const id = new URLSearchParams(location.search).get("review");
    fromLink.current = true;
    const pending = queue.find((q: any) => q.id === id);
    if (pending) {
      review(pending);
      page(3);
    }
  }, [graph]);
  function go(s: string) {
    history.replaceState(
      null,
      "",
      "/projects/" +
        pid +
        (view ? "/views/" + view.id : "/canvas") +
        (s ? "?at=" + encodeURIComponent(s) : ""),
    );
    seek(s);
    page(0);
    review(null);
  }
  function showReview(e: any) {
    review(e);
    page(3);
  }
  function askAbout(context: any) {
    scope(context);
    setThread("");
    record([]);
    show(null);
    type("Why was row " + context.row_key + " excluded?");
    page(1);
  }
  const setup = useResource("v2/assistant");
  const model = setup?.default_model || "offline";
  async function send(message: string) {
    const asked = message.trim();
    if (!asked || (live && !live.error)) return;
    const epoch = threadEpoch.current;
    const abort = (halt.current = new AbortController());
    const patch = (v: Partial<Live>) => show((l) => (l ? { ...l, ...v } : l));
    show({ message: asked, steps: [], text: "" });
    type("");
    try {
      const tid =
        thread ||
        (
          await api(root(pid) + "/threads", "POST", {
            subject: asked.slice(0, 60),
          })
        ).id;
      if (epoch !== threadEpoch.current) return;
      setThread(tid);
      const req = {
        message: asked,
        model,
        selection,
        zone: localZone(),
        at: at ? graph?.cursor : undefined,
        time: at ? graph?.time : undefined,
      };
      const route = root(pid) + "/threads/" + tid + "/messages";
      const hear = (e: any) => {
        if (abort.signal.aborted) return;
        show((l) => {
          if (!l) return l;
          if (e.type === "turn") return { ...l, turn: e.id };
          if (e.type === "step") return { ...l, steps: [...l.steps, e] };
          if (e.type === "delta") return { ...l, text: l.text + e.text };
          return e.type === "reset" ? { ...l, text: "" } : l;
        });
      };
      let result = await stream(route, req, hear, abort.signal);
      if (result.status === "confirmation_required") {
        const answer = await new Promise<string>((resolve) =>
          patch({ permit: { ...result, resolve } }),
        );
        if (epoch !== threadEpoch.current) return;
        if (answer === "cancel") {
          show(null);
          type(asked);
          return;
        }
        patch({ permit: undefined });
        result = await stream(
          route,
          {
            ...req,
            confirm_egress: true,
            egress_digest: result.egress_digest,
            allow_for_project: answer === "project",
          },
          hear,
          abort.signal,
        );
        if (result.status === "confirmation_required")
          throw Error("The project changed while you were deciding. Try again.");
      }
      if (epoch !== threadEpoch.current || abort.signal.aborted) return;
      record((t) => [...t, result]);
      show(null);
    } catch (e) {
      if (abort.signal.aborted) return;
      patch({
        permit: undefined,
        error: e instanceof Error ? e.message : String(e),
      });
    }
  }
  function stop() {
    const id = live?.turn;
    halt.current?.abort();
    show(null);
    if (id)
      api(root(pid) + "/turns/" + id + "/cancel", "POST", {}).catch(() => {});
  }
  const visit = (id: string) => {
    focus("box:" + id);
    page(0);
  };
  if (!projects) return <div className="v-mobile v-ui">Opening…</div>;
  return (
    <main className="v-mobile v-ui">
      <div className="v-line">
        <strong>AUTO</strong>
        <select
          aria-label="Project"
          value={pid || ""}
          onChange={(e) => {
            pick(e.target.value);
            focus("");
            go("");
          }}
        >
          {projects.map((p: any) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
        <button
          onClick={() =>
            api("auth/logout", "POST")
              .then(() => location.reload())
              .catch(warn)
          }
        >
          Sign out
        </button>
      </div>
      {!pid ? (
        <p>
          Create a project on your desktop or tablet to start inspecting its
          work here.
        </p>
      ) : (
        <>
          {at ? (
            <button className="v-error" onClick={() => go("")}>
              {graph && new Date(graph.time).toLocaleString()} · Back to now
            </button>
          ) : null}
          <h1>{tabs[tab]}</h1>
          {tab === 0 && graph && (
            <>
              <select
                aria-label="View or source"
                value={choice || view?.id || ""}
                onChange={(e) => focus(e.target.value)}
              >
                <option value="">Project</option>
                {graph.views.map((v: any) => (
                  <option key={v.id} value={v.id}>
                    {v.name}
                  </option>
                ))}
                {graph.boxes.map((v: any) => (
                  <option key={v.id} value={"box:" + v.id}>
                    {v.name}
                  </option>
                ))}
              </select>
              {view || currentBox ? (
                <Readout
                  key={pid + choice}
                  pid={pid}
                  at={at}
                  d={view?.definition || { box: currentBox.id, items: [table] }}
                  scope={askAbout}
                  locked={!!at || currentRole === "viewer"}
                  onReview={showReview}
                />
              ) : choice ? (
                <p>Unavailable at this cursor.</p>
              ) : (
                <>
                  {graph.boxes.map((box: any) => (
                    <button
                      className="v-entry"
                      key={box.id}
                      onClick={() => focus("box:" + box.id)}
                    >
                      {box.name}
                      <small>
                        {graph.executions.find((r: any) => r.box_id === box.id)
                          ?.state || "Idle"}
                      </small>
                      <ChevronRight size={16} />
                    </button>
                  ))}
                </>
              )}
              {graph.slots.length > 0 && <h2>Published</h2>}
              {graph.slots.map((cap: any) =>
                Object.entries(cap.slots || {}).map(
                  ([key, slot]: [string, any]) =>
                    slot?.file_id && (
                      <a
                        key={cap.id + key}
                        href={
                          "/api/v2/projects/" + pid + "/files/" + slot.file_id
                        }
                      >
                        {key}
                        <ArrowUpRight size={16} />
                      </a>
                    ),
                ),
              )}
            </>
          )}
          {tab === 1 && (
            <form
              className="v-chat"
              onSubmit={(e) => {
                e.preventDefault();
                send(question);
              }}
            >
              {turns.map((t, i) => (
                <Turn
                  key={t.id}
                  turn={t}
                  mine
                  boxes={graph?.boxes || []}
                  jump={visit}
                  ask={send}
                  busy={!!live}
                  last={!live && i === turns.length - 1}
                />
              ))}
              {live && (
                <LiveTurn
                  live={live}
                  boxes={graph?.boxes || []}
                  jump={visit}
                  stop={stop}
                  retry={() => send(live.message)}
                />
              )}
              {selection.box_id && (
                <p className="quiet">
                  About {title(selection.box_id)}
                  {selection.row_key ? ", row " + selection.row_key : ""}
                </p>
              )}
              <textarea
                aria-label="Question"
                rows={2}
                required
                value={question}
                onChange={(e) => type(e.target.value)}
                placeholder="Ask anything"
              />
              <button
                className="v-primary"
                disabled={!question.trim() || (!!live && !live.error)}
              >
                Ask AUTO
              </button>
              {selection.file_id && (
                <a
                  href={
                    "/api/v2/projects/" + pid + "/files/" + selection.file_id
                  }
                >
                  Read source <ArrowUpRight size={16} />
                </a>
              )}
            </form>
          )}
          {tab === 2 && (
            <>
              {timeline?.history.map((evt: any) => (
                <button
                  className="v-entry"
                  key={evt.seq}
                  onClick={() => go(evt.cursor)}
                >
                  <span>
                    {evt.message || evt.kind}
                    <br />
                    <small>{time(evt.recorded_at_ms)}</small>
                  </span>
                  <ChevronRight size={16} />
                </button>
              ))}
            </>
          )}
          {tab === 3 &&
            (pending && !at && currentRole !== "viewer" ? (
              <>
                <button onClick={() => review(null)}>
                  <ArrowLeft size={16} /> All pending
                </button>
                <h2>{title(pending.box_id)}</h2>
                <Review
                  key={pending.id}
                  pid={pid}
                  run={pending}
                  close={() => {
                    review(null);
                    refresh(tick + 1);
                  }}
                />
              </>
            ) : (
              <>
                {!queue.length && <p>No pending decisions.</p>}
                {queue.map((e: any) => (
                  <button
                    className="v-entry"
                    key={e.id}
                    disabled={!!at || currentRole === "viewer"}
                    onClick={() => review(e)}
                  >
                    {title(e.box_id)}
                    <small>{time(e.queued_at)}</small>
                    <ChevronRight size={16} />
                  </button>
                ))}
              </>
            ))}
          <nav aria-label="Operator tools">
            {tabs.map((t, i) => {
              const Icon = icons[i];
              return (
                <button
                  key={t}
                  aria-current={tab === i ? "page" : undefined}
                  onClick={() => {
                    page(i);
                    review(null);
                  }}
                >
                  <Icon size={19} />
                  {t}
                  {i === 3 && queue.length ? " · " + queue.length : ""}
                </button>
              );
            })}
          </nav>
        </>
      )}
    </main>
  );
}

function ExtraSource({ pid, d, change, at, boxes }: any) {
  const [expanded, set] = useState(false),
    [selected, choose] = useState("");
  const detail = useProjection(
    pid,
    expanded && selected ? { box: selected, items: [table] } : null,
    at,
    {},
    0,
  );
  if (at || d.edge) return null;
  return (
    <details
      onToggle={(e) => set(e.currentTarget.open)}
      className="join-sources"
    >
      <summary>Combine files</summary>
      <select
        aria-label="Another source"
        value={selected}
        onChange={(e) => choose(e.target.value)}
      >
        <option value="">Choose another tool…</option>
        {boxes.map((b: any) => (
          <option key={b.id} value={b.id}>
            {b.name}
          </option>
        ))}
      </select>
      {selected &&
        detail?.files?.map((f: any) => (
          <button
            key={f.name}
            onClick={() => {
              const src =
                (detail.authored ? "asset:" : "output:") +
                selected +
                "/" +
                f.name;
              const old = d.items.filter((x: any) => x.source !== src);
              change({
                layout: "grid",
                items: [...old, { label: f.name, kind: "table", source: src }],
              });
            }}
          >
            Add {f.name}
          </button>
        ))}
      {selected && detail && !detail.files?.length && (
        <small>No file to display yet.</small>
      )}
      {d.items
        .filter((i: any) => i.source)
        .map((item: any, i: number) => (
          <button
            key={i}
            onClick={() =>
              change({ items: d.items.filter((j: any) => j !== item) })
            }
          >
            Remove {item.label || "source"}
          </button>
        ))}
    </details>
  );
}

function FilterRows({ d, edit, data, pid, at }: any) {
  const [open, set] = useState(false),
    [key, field] = useState(""),
    [values, choose] = useState<string[]>([]);
  const source = useProjection(
    pid,
    open
      ? {
          box: d.box,
          edge: d.edge,
          file: d.file,
          source: d.source,
          items: [table],
        }
      : null,
    at,
    {},
    0,
  );
  const target = d.items.find((i: any) => i.kind === "table");
  const possible = Array.from(
    new Set<string>(
      (source?.rows || [])
        .map((r: any) => r[key])
        .filter((x: any) => typeof x === "string"),
    ),
  );
  const selected = values.filter((v) => possible.includes(v));
  function apply(filter?: string) {
    const items = d.items.map((i: any) =>
      i === target ? { ...target, filter } : i,
    );
    edit({ items, evaluator: "jaq-1" });
    set(false);
    choose([]);
    field("");
  }
  return (
    <div className="filter-rows">
      <button aria-expanded={open} onClick={() => set(!open)}>
        Filter rows
      </button>
      {target.filter && <button onClick={() => apply()}>Clear rule</button>}
      {open && (
        <>
          <select
            aria-label="Filter column"
            value={key}
            onChange={(e) => {
              field(e.target.value);
              choose([]);
            }}
          >
            <option value="">Choose a column</option>
            {(source?.fields || data.fields || [])
              .filter((s: string) => /^[A-Za-z_][A-Za-z0-9_]*$/.test(s))
              .map((s: string) => (
                <option key={s}>{s}</option>
              ))}
          </select>
          {key && (
            <div>
              {possible.map((v) => (
                <button
                  key={v}
                  aria-pressed={values.includes(v)}
                  onClick={() =>
                    choose(
                      values.includes(v)
                        ? values.filter((x) => x !== v)
                        : [...values, v],
                    )
                  }
                >
                  {v || "Empty"}
                </button>
              ))}
              <small>Values from the first 50 rows</small>
            </div>
          )}
          <button
            className="v-primary"
            disabled={!selected.length}
            onClick={() => {
              const list = selected
                .map((v) => "." + key + " == " + JSON.stringify(v))
                .join(" or ");
              apply(
                [target.filter, list]
                  .filter(Boolean)
                  .map((x) => "(" + x + ")")
                  .join(" and "),
              );
            }}
          >
            Apply filter
          </button>
        </>
      )}
    </div>
  );
}
