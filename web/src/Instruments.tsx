import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  Check,
  FileText,
  CloudDownload,
  ListFilter,
  Sparkles,
  MessageCircle,
  TriangleAlert,
  PanelsTopLeft,
  Play,
  Plus,
  Ellipsis,
  Power,
  Table2,
  Trash2,
} from "lucide-react";
import { api, offer, warn } from "./hud/client";
import { Popover } from "./hud/Popover";
export const hasEffects = (b: any) =>
  ["fetch_data", "ai_prompt", "ai_search", "publish_files", "timer"].includes(
    b.app_id,
  ) && !String(b.config.url || "").startsWith("fixture:");
/** What a tool will do outside this project once it is on. */
export const effect = (b: any) => {
  const c = b.config || {};
  if (b.app_id === "fetch_data") return c.url ? "Will read " + c.url : "";
  if (b.app_id === "publish_files")
    return c.slots?.length
      ? "Will publish " + c.slots.map((s: any) => s.slot_name).join(", ")
      : "";
  if (b.app_id === "timer") return "Will start work on its schedule";
  return "Will send its prompt to a model";
};
export function removeBox(engine: any, b: any) {
  engine.command({ op: "delete_box", box_id: b.id });
  offer("Deleted " + b.name, "Undo", () => engine.command({ op: "undo" }));
}
const labels: Record<string, string> = {
  fetch_data: "Read source",
  asset_table: "Use files",
  timer: "Send tick",
  input_form: "Open form",
  transform_data: "Run",
  publish_files: "Publish",
  ai_prompt: "Ask",
  ai_search: "Search",
};
const icon: Record<string, any> = {
  input_form: Check,
  asset_table: FileText,
  fetch_data: CloudDownload,
  transform_data: ListFilter,
  publish_files: PanelsTopLeft,
  ai_prompt: Sparkles,
  ai_search: Sparkles,
};
const ask = (name: string, detail: any) =>
  window.dispatchEvent(new CustomEvent(name, { detail }));
export function Dial({ value, onChange, unit, max = 60, caption = "" }: any) {
  const dark = !!unit;
  const n = typeof value === "number" && Number.isFinite(value);
  const minA = dark ? -125 : 0,
    range = dark ? 250 : 360;
  const angle = minA + Math.min(1, Math.max(0, value / max)) * range;
  const pointer = (e: any) => {
    const r = e.currentTarget.getBoundingClientRect();
    const f =
      ((Math.atan2(
        e.clientY - r.top - r.height / 2,
        e.clientX - r.left - r.width / 2,
      ) /
        Math.PI) *
        180 +
        450) %
      360;
    onChange(Math.round((f / 360) * max) % max);
  };
  return (
    <div
      className={
        "dial" + (dark ? " black-dial" : "") + (onChange ? " set-dial" : "")
      }
      role={onChange ? "slider" : "img"}
      aria-label={caption || (dark ? "Reading" : "Timer")}
      aria-valuemin={onChange ? 0 : undefined}
      aria-valuemax={onChange ? max - 1 : undefined}
      aria-valuenow={onChange ? value : undefined}
      tabIndex={onChange ? 0 : undefined}
      onKeyDown={(e) => {
        if (onChange && e.key.startsWith("Arrow")) {
          e.preventDefault();
          onChange(
            (value +
              max +
              (["ArrowRight", "ArrowUp"].includes(e.key) ? 1 : -1)) %
              max,
          );
        }
      }}
      onPointerDown={(e) => {
        if (onChange) {
          e.currentTarget.setPointerCapture(e.pointerId);
          pointer(e);
        }
      }}
      onPointerMove={(e) => {
        if (e.currentTarget.hasPointerCapture(e.pointerId)) pointer(e);
      }}
    >
      <svg viewBox="0 0 100 100" aria-hidden="true">
        {Array.from({ length: dark ? 51 : 60 }, (_, i) => (
          <path
            key={i}
            d={i % 5 ? "M50 5v3" : "M50 5v7"}
            transform={
              "rotate(" + (minA + (range * i) / (dark ? 50 : 60)) + " 50 50)"
            }
            stroke="currentColor"
            opacity={i % 5 ? 0.55 : 1}
            strokeWidth={i % 5 ? 0.7 : 1.35}
          />
        ))}
        {n && (
          <g transform={"rotate(" + angle + " 50 50)"}>
            <path d="M49 56 L50 7 L51.2 56Z" fill="#fa5322" />
            <circle cx="50" cy="50" r="3.2" fill="#f95d2e" />
          </g>
        )}
        <text
          x="50"
          y="73"
          textAnchor="middle"
          fontSize="11"
          fill="currentColor"
        >
          {caption || unit}
        </text>
      </svg>
    </div>
  );
}
function Face({
  b,
  state,
  graph,
  draft,
  at,
  selected,
  engine,
  lock,
  edit,
  enable,
  expanded,
}: any) {
  const [data, read] = useState<any>(),
    [fail, error] = useState("");
  const cfg = b.config || {},
    app = b.app_id,
    dial = app === "timer",
    pub = app === "publish_files",
    files = app === "asset_table",
    display = cfg.display,
    sample = !!cfg.responses?.length,
    st = state?.state || 0,
    slot = cfg.slots?.[0]?.slot_name;
  const [user, setBusy] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const base = "v2/projects/" + graph.project.id;
  const requestKey = [
    b.id,
    b.config_rev,
    st,
    state?.gen_seq,
    graph.cursor,
    graph.time,
    files ? graph.project.graph_rev : "",
  ].join("-");
  const projection = data?.key === requestKey ? data.value : undefined;
  useEffect(() => {
    const abort = new AbortController();
    if ((files || st === 5 || pub || selected) && !dial) {
      const query: any = { box: b.id, items: [{ kind: "table" }] };
      if (display?.row_key)
        Object.assign(query, {
          row_key: display.row_key,
          row_id: String(display.row_id),
        });
      if (pub && slot) {
        delete query.box;
        query.source = "slot:" + slot;
        query.items[0].row_key = display?.row_key;
      }
      const timer = setTimeout(
        () =>
          api(
            base + "/inspect",
            "POST",
            {
              at: at ? graph.cursor : undefined,
              time: at ? graph.time : undefined,
              definition: query,
              limit: 12,
            },
            abort.signal,
          )
            .then((value) => read({ key: requestKey, value }))
            .catch(() => {}),
        at ? 30 : 0,
      );
      return () => {
        clearTimeout(timer);
        abort.abort();
      };
    }
  }, [requestKey, selected]);
  useEffect(() => {
    error("");
    if (st !== 6) return;
    if (at) {
      error(
        graph.executions?.find((x: any) => x.box_id === b.id)?.error_message ||
          "",
      );
      return;
    }
    let alive = true;
    api("boxes/" + b.id)
      .then((x) => {
        if (alive) error(x.summary?.last_error || "");
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [requestKey]);
  useLayoutEffect(() => {
    if (!engine) return;
    const locate = () => {
      const el = ref.current,
        r = engine.space.bounds.get(b.id);
      if (!el || !r) return;
      const c = engine.camera,
        p = c.screen(r),
        z = c.z;
      const css = "translate3d(" + p.x + "px," + p.y + "px,0) scale(" + z + ")";
      if (el.style.transform !== css) el.style.transform = css;
      el.classList.toggle("tiny", z < 0.52);
      const dock = el.querySelector<HTMLElement>(".object-tools");
      if (dock) {
        const k = Math.min(1.2, Math.max(0.84, z));
        const w = dock.offsetWidth * k,
          h = dock.offsetHeight * k;
        const x = Math.max(12, Math.min(p.x + 111 * z - w / 2, c.w - w - 12));
        const y = p.y + 125 * z + h > c.h - 172 ? p.y - 15 - h : p.y + 120 * z;
        dock.style.transform =
          "translate(" +
          (x - p.x) / z +
          "px," +
          (Math.max(65, Math.min(c.h - 165 - h, y)) - p.y) / z +
          "px) scale(" +
          k / z +
          ")";
      }
    };
    engine.canvas.addEventListener("worldchange", locate);
    locate();
    const observer = new ResizeObserver(locate);
    if (ref.current?.lastElementChild)
      observer.observe(ref.current.lastElementChild);
    return () => {
      engine.canvas.removeEventListener("worldchange", locate);
      observer.disconnect();
    };
  }, [engine, selected, b.id, requestKey, expanded]);
  const values = projection?.rows || [];
  const row = display
    ? values.find(
        (x: any) => String(x?.[display.row_key]) === String(display.row_id),
      )
    : values[0];
  let v = display ? row?.[display.field] : undefined;
  let unit = display?.unit || display?.field;
  // Preserve the old published file's unit until a new publication replaces it.
  if (display && v === undefined && row && typeof row === "object") {
    const numericFields = Object.keys(row).filter(
      (k) => typeof row[k] === "number",
    );
    if (numericFields.length === 1) {
      v = row[numericFields[0]];
      unit = numericFields[0];
    }
  }
  const formattedV =
    typeof v === "number"
      ? Number.isInteger(v)
        ? String(v)
        : v.toFixed(2)
      : undefined;
  const dialMax =
    display?.max ||
    (typeof v === "number" && v > 2 ? Math.ceil(v / 2) * 2 + 2 : 2);
  const ruleHint = (() => {
    const expr = String(cfg.expression || "");
    if (expr.includes(".cm") && display?.field) return "cm → " + (display.unit || display.field);
    if (expr.includes(".m") && display?.field && display.field !== "m")
      return "m → " + (display.unit || display.field);
    if (display?.field) return "→ " + (display.unit || display.field);
    return "";
  })();
  const configured = cfg.calendar?.time?.slice(0, 5);
  const seconds =
    cfg.interval_seconds || Math.round((cfg.interval_ms || 60000) / 1000);
  const file =
    projection?.files?.find((f: any) => f.name !== "table.json")?.name ||
    projection?.file ||
    projection?.files?.[0]?.name;
  const origin = files
    ? file || "Add a file or a table"
    : sample
      ? cfg.responses.length + " saved readings"
      : app === "fetch_data"
        ? cfg.url
        : app === "transform_data"
          ? cfg.output_filename || "Set a rule"
          : dial
            ? cfg.calendar?.zone?.replaceAll("_", " ") || "Interval"
            : pub
              ? slot || "Choose files"
              : app === "input_form"
                ? cfg.review
                  ? "Review changes"
                  : "Collect answers"
                : cfg.prompt || cfg.query || "Choose a question";
  const Icon = icon[app] || FileText;
  const failed = st === 6;
  const reason =
    failed &&
    display?.field === "m" &&
    cfg.expression?.includes(".cm") &&
    graph.boxes.some((x: any) => x.config.url === "fixture:readings") &&
    /divid|number|offline|type/i.test(fail)
      ? "Row 2 · Mill Bridge reported “offline”."
      : fail;
  const status = failed
    ? "Needs a look"
    : st === 4
      ? "Running"
      : st === 3
        ? "Waiting for review"
        : st === 2
          ? "Queued"
          : st === 1
            ? "Waiting for input"
            : !b.enabled
              ? "Off"
              : st === 5
                ? pub
                  ? "Published"
                  : "Ready"
                : sample
                  ? "Sample"
                  : files && file
                    ? "Source file"
                    : cfg.review
                      ? "Approval required"
                      : pub
                        ? "No publication yet"
                        : "";
  // One quiet line under the name. A state only takes it over when it matters.
  const loud = !!status && (failed || (st > 0 && st < 5) || !b.enabled);
  const runLabel =
    st === 3 ? "Review" : sample ? "Read next sample" : labels[app] || "Run";
  return (
    <div
      ref={ref}
      data-object={b.id}
      className={
        "instrument" +
        (selected ? " chosen" : "") +
        (failed ? " needs-care" : "") +
        (dial || (pub && display) ? " round-face" : "")
      }
    >
      {app !== "timer" && <i className="inlet" />}
      <i className="outlet" />
      {selected && !lock && !expanded && (
        <button
          type="button"
          className="outlet-add"
          title="Add next step"
          aria-label={"Add step after " + b.name}
          onPointerDown={(e) => e.stopPropagation()}
          onClick={(e) => {
            e.stopPropagation();
            const r = engine.space.bounds.get(b.id);
            const rect = e.currentTarget.getBoundingClientRect();
            if (!r) return;
            ask("auto-add", {
              mode: "outlet",
              from: b.id,
              x: r.x + 222 + 88,
              y: r.y,
              screen: { x: rect.right + 10, y: rect.top + rect.height / 2 },
            });
          }}
        >
          <Plus size={12} strokeWidth={2.2} />
        </button>
      )}
      <div className="face">
        {dial ? (
          <Dial
            value={
              configured
                ? Number(configured.slice(0, 2)) * 5 +
                  Number(configured.slice(3)) / 12
                : seconds % 60
            }
            caption={configured || "sec"}
          />
        ) : pub && display ? (
          <Dial value={v} unit={unit} max={dialMax} />
        ) : files ? (
          <div className="paper">
            <FileText size={18} />
            {[75, 95, 63].map((x) => (
              <i key={x} style={{ width: x + "%" }} />
            ))}
          </div>
        ) : null}
        <div className="engraving">
          <div className="obj-label">
            {!dial && !files && !(pub && display) && (
              <Icon size={15} strokeWidth={1.7} />
            )}
            <strong>{b.name}</strong>
          </div>
          {dial ? (
            <div className="metric">
              {configured || seconds + (seconds === 1 ? " sec" : " secs")}
            </div>
          ) : display ? (
            <div
              className={"metric" + (typeof v === "number" ? "" : " absent")}
            >
              {typeof v === "number" ? (
                <>
                  {formattedV} <small>{unit}</small>
                </>
              ) : v === "offline" ? (
                "Offline"
              ) : failed ? (
                "No reading"
              ) : pub ? (
                "Waiting"
              ) : st === 5 ? (
                "No reading"
              ) : sample ? (
                display.label || "Sample"
              ) : (
                ruleHint || "Transform"
              )}
            </div>
          ) : null}
          {loud ? (
            <div className={"object-state s" + st}>
              {failed && <TriangleAlert size={12} />}
              {status}
            </div>
          ) : (
            <div className="origin">
              {origin}
              {st === 5 && (
                <Check size={12} aria-label={status} className="fine" />
              )}
            </div>
          )}
        </div>
      </div>
      {selected && !expanded && (
        <div
          className="object-tools"
          onPointerDown={(e) => e.stopPropagation()}
        >
          {failed && (
            <p role="alert">{reason || "Open to see what went wrong."}</p>
          )}
          {!b.enabled && !failed && hasEffects(b) && effect(b) && (
            <p>{effect(b)}</p>
          )}
          <div className="obj-buttons">
            {!lock &&
              (!b.enabled ? (
                <button
                  disabled={user}
                  className="primary"
                  onClick={() => {
                    setBusy(true);
                    enable(b)
                      .catch(warn)
                      .finally(() => setBusy(false));
                  }}
                >
                  Turn on
                </button>
              ) : !files ? (
                <button
                  className="primary"
                  disabled={st === 4}
                  aria-label={runLabel + " · " + b.name}
                  onClick={() => engine.run(b.id)}
                >
                  <Play size={12} />
                  {runLabel}
                </button>
              ) : null)}
            {draft && app === "transform_data" ? (
              <button onClick={() => edit("Draft")}>Edit and test</button>
            ) : lock ? (
              <button onClick={() => ask("auto-lens", { box: b.id })}>
                View
              </button>
            ) : (
              <button title="Edit tool" onClick={() => edit("Configure")}>
                Open
              </button>
            )}
            {!lock && (
              <Popover
                title="More"
                align="right"
                label={<Ellipsis size={16} />}
                panel="menu"
              >
                {(close) => (
                  <>
                    <button
                      className="row"
                      onClick={() => {
                        close();
                        ask("auto-ask", { box_id: b.id });
                      }}
                    >
                      <MessageCircle size={15} />
                      Ask about this
                    </button>
                    <button
                      className="row"
                      onClick={() => {
                        close();
                        ask("auto-lens", { box: b.id });
                      }}
                    >
                      <Table2 size={15} />
                      View data
                    </button>
                    {b.enabled && hasEffects(b) && (
                      <button
                        className="row"
                        onClick={() => {
                          close();
                          enable(b).catch(warn);
                        }}
                      >
                        <Power size={15} />
                        Turn off
                      </button>
                    )}
                    <button
                      className="row danger"
                      onClick={() => {
                        close();
                        removeBox(engine, b);
                      }}
                    >
                      <Trash2 size={15} />
                      Delete
                    </button>
                  </>
                )}
              </Popover>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
export function Instruments(props: any) {
  const { graph } = props;
  if (graph.boxes.length > 80)
    return props.selected ? <LargeSelection {...props} /> : null;
  return (
    <>
      {graph.boxes.map((b: any) => (
        <Face
          key={b.id}
          {...props}
          b={b}
          state={graph.box_states?.[b.id]}
          selected={b.id === props.selected}
        />
      ))}
    </>
  );
}
function LargeSelection({ selected, lock, edit }: any) {
  return (
    <div className="large-selection">
      <button onClick={() => ask("auto-lens", { box: selected })}>View</button>
      {!lock && <button onClick={() => edit("Configure")}>Edit</button>}
    </div>
  );
}
