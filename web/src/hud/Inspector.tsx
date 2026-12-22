import { useState, useEffect } from "react";
import {
  Ellipsis,
  Link,
  Play,
  Plus,
  Power,
  RotateCw,
  Square,
  Table2,
  Trash2,
  X,
} from "lucide-react";
import { api, useResource, warn } from "./client";
import { Popover, Twice } from "./Popover";
import { Assets, FileList } from "./Files";
import { Dial, hasEffects, removeBox } from "../Instruments";

function Editor({ value, save }: { value: any; save: (v: any) => void }) {
  const [text, set] = useState(JSON.stringify(value, null, 2));
  useEffect(() => set(JSON.stringify(value, null, 2)), [value]);
  return (
    <>
      <textarea
        className="code"
        rows={8}
        spellCheck={false}
        value={text}
        onChange={(e) => set(e.target.value)}
      />
      <button
        onClick={() => {
          try {
            save(JSON.parse(text));
          } catch (e) {
            warn(e);
          }
        }}
      >
        Apply JSON
      </button>
    </>
  );
}
function Links({ detail, reload }: any) {
  const current = detail.capabilities.filter((c: any) => !c.revoked_at);
  if (!current.length && detail.box.app_id !== "input_form") return null;
  const update = (path: string, data?: any) =>
    api(path, "POST", data).then(reload).catch(warn);
  return (
    <>
      <div className="line">
        <h3>Public links</h3>
        {detail.box.app_id === "input_form" && (
          <button
            onClick={() =>
              update(`boxes/${detail.box.id}/capabilities`, {
                kind: "public_form",
              })
            }
          >
            <Plus size={14} /> Create link
          </button>
        )}
      </div>
      {current.map((c: any) => (
          <div className="line" key={c.id}>
            <a href={c.url} target="_blank" rel="noreferrer">
              <Link size={13} />
              {c.kind.replaceAll("_", " ")}
            </a>
            <button
              title="Copy URL"
              onClick={() =>
                navigator.clipboard
                  .writeText(c.url)
                  .then(() => warn("Link copied"))
                  .catch(warn)
              }
            >
              Copy
            </button>
            <Twice
              title="Rotate link"
              label={<RotateCw size={14} />}
              sure="Replace link?"
              act={() => update(`capabilities/${c.id}/rotate`)}
            />
            <Twice
              title="Revoke link"
              label={<Trash2 size={14} />}
              sure="Stop sharing?"
              act={() => update(`capabilities/${c.id}/revoke`)}
            />
          </div>
        ))}
    </>
  );
}

/** The tool's latest output, small enough to read at a glance. */
function Result({ b, state, files, view }: any) {
  const [data, set] = useState<any>();
  const slot = b.app_id === "publish_files" && b.config.slots?.[0]?.slot_name;
  useEffect(() => {
    let alive = true;
    const items = [{ kind: "table" }];
    api("v2/projects/" + b.project_id + "/inspect", "POST", {
      definition: slot
        ? { source: "slot:" + slot, items }
        : { box: b.id, items },
      limit: 5,
    })
      .then((v) => alive && set(v))
      .catch(() => alive && set(null));
    return () => {
      alive = false;
    };
  }, [b.id, state?.gen_seq, state?.state, slot]);
  const rows = (data?.rows || []).filter((r: any) => r && typeof r === "object");
  const names = [
    ...new Set<string>(rows.flatMap((r: any) => Object.keys(r))),
  ].slice(0, 5);
  const shown = files.filter((f: any) => f.display_name !== "table.json");
  if (!rows.length && !shown.length) return null;
  return (
    <section className="result" aria-label="Latest result">
      {rows.length > 0 && (
        <div className="rich-table">
          <table>
            <thead>
              <tr>
                {names.map((n) => (
                  <th key={n}>{n}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.slice(0, 5).map((r: any, i: number) => (
                <tr key={i}>
                  {names.map((n) => (
                    <td key={n}>
                      {r[n] == null
                        ? "–"
                        : typeof r[n] === "object"
                          ? JSON.stringify(r[n])
                          : String(r[n])}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {shown.length > 0 && (
        <div className="result-files">
          {shown.slice(0, 4).map((f: any) => (
            <button key={f.id} onClick={() => view(f)}>
              {f.display_name}
            </button>
          ))}
        </div>
      )}
    </section>
  );
}

const unsaved = new Map<string, any>();
export function Inspector({
  enable,
  userId,
  box: b,
  app,
  state,
  stream,
  close,
  open,
  engine,
  view,
}: any) {
  const [past, showPast] = useState(false),
    [tick, refresh] = useState(0),
    [pending, busy] = useState(false);
  const draftKey = JSON.stringify([userId, b.project_id, b.id]);
  const [draft, set] = useState<any>(() => unsaved.get(draftKey)),
    [preview, output] = useState(""),
    [cursor, page] = useState("");
  const reload = () => refresh((n) => n + 1);
  const path = `boxes/${b.id}`,
    detail = useResource(path, tick),
    history = useResource(
      `${path}/generations?limit=${past ? 12 : 1}${cursor}`,
      tick,
    );
  const atomicPath =
    "v2/projects/" + b.project_id + "/" + path + "/save-and-run";
  const transform = b.app_id === "transform_data";
  const initialBindings = useResource(
    transform ? atomicPath : "",
    b.config_rev,
  );
  const bindings = draft?.bindings || initialBindings;
  const canSaveRun =
    transform &&
    draft &&
    bindings &&
    draft.name === b.name &&
    draft.fan_in_policy === b.fan_in_policy &&
    draft.enabled === b.enabled &&
    JSON.stringify(draft.config.inputs) === JSON.stringify(b.config.inputs) &&
    JSON.stringify(draft.config.matching) ===
      JSON.stringify(b.config.matching) &&
    draft.config_rev === bindings.expected_config_rev;
  const secretList = useResource(`secrets?project_id=${b.project_id}`);
  const snapshot = draft || b,
    cfg = snapshot.config;
  useEffect(() => {
    reload();
    page("");
  }, [state?.state, b.config_rev, state?.gen_seq]);
  const update = (patch: any) => {
    const v = { ...snapshot, bindings, ...patch };
    output("");
    unsaved.set(draftKey, v);
    set(v);
  };
  const change = (config: any) => update({ config });
  const props = app?.config_schema?.properties || {};
  const run = detail?.recent_runs?.find(([r]: any) =>
    ["queued", "waiting_human", "waiting_inputs", "running"].includes(r.state),
  )?.[0];
  const current = history?.generations.find(
    (g: any) => g.generation.id === detail?.box.current_generation_id,
  );
  async function commit(start = false) {
    busy(true);
    try {
      const rev = b.config_rev;
      if (start && draft) {
        if (!canSaveRun) throw Error("Save these changes first.");
        await api(atomicPath, "POST", { ...bindings, config: cfg });
        unsaved.delete(draftKey);
        set(null);
        output("");
        reload();
        return;
      }
      if (draft) {
        await api(path, "PATCH", {
          expected_config_rev: draft.config_rev,
          name: draft.name,
          config: cfg,
          fan_in_policy: draft.fan_in_policy,
          enabled: draft.enabled,
        });

        unsaved.delete(draftKey);
        set(null);
      }
      if (start) {
        if (b.app_id === "input_form") open({ ...b, config: cfg }, run);
        else await api(`${path}/runs`, "POST", { expected_config_rev: rev });
      }
      reload();
    } catch (e) {
      warn(e);
    } finally {
      busy(false);
    }
  }
  async function previewTransform() {
    busy(true);
    output("");
    try {
      const original = await api(atomicPath);
      if (original.expected_config_rev !== snapshot.config_rev)
        throw Error(
          "The saved transform changed. Your draft has been retained.",
        );
      const result = await api(path + "/preview", "POST", cfg);
      const checked = await api(atomicPath);
      if (JSON.stringify(original) !== JSON.stringify(checked))
        throw Error(
          "Inputs or the project changed during preview. Preview again.",
        );
      if (draft) update({ bindings: original });
      output(result.output);
    } catch (e) {
      warn(e);
    } finally {
      busy(false);
    }
  }
  function field(key: string) {
    const schema = props[key] || {},
      v = cfg[key],
      type = schema.type;
    if (key === "rows" && b.app_id === "asset_table") return null;
    const assign = (value: any) => change({ ...cfg, [key]: value });
    const label =
      (
        {
          output_filename: "Save the result as",
          expression: "Rule",
          url: "Address",
          prompt: "What to ask",
          query: "Search for",
          require_review: "Require review",
          query_template: "Search for",
          review: "Ask for approval",
        } as any
      )[key] ||
      schema.title ||
      key.replaceAll("_", " ");
    if (type === "array" || type === "object" || (v && typeof v === "object"))
      return (
        <details key={key}>
          <summary>{label}</summary>
          <Editor value={v ?? (type === "array" ? [] : {})} save={assign} />
        </details>
      );
    return (
      <label key={key}>
        {label}
        {schema.enum ? (
          <select value={v ?? ""} onChange={(e) => assign(e.target.value)}>
            <option value="">Default</option>
            {schema.enum.map((x: string) => (
              <option key={x}>{x}</option>
            ))}
          </select>
        ) : type === "boolean" || typeof v === "boolean" ? (
          <input
            type="checkbox"
            checked={!!v}
            onChange={(e) => assign(e.target.checked)}
          />
        ) : /expression|prompt|template|description/.test(key) ? (
          <textarea
            rows={5}
            className={key === "expression" ? "code" : ""}
            spellCheck={key !== "expression"}
            value={v ?? ""}
            onChange={(e) => assign(e.target.value)}
          />
        ) : (
          <input
            type={
              type === "number" || type === "integer" || typeof v === "number"
                ? "number"
                : "text"
            }
            list={key.includes("secret") ? "secrets" : "vars"}
            value={v ?? ""}
            onChange={(e) =>
              assign(
                e.target.type === "number" && e.target.value
                  ? +e.target.value
                  : e.target.value,
              )
            }
          />
        )}
      </label>
    );
  }
  return (
    <section
      className="panel inspector tool-editor"
      role="dialog"
      aria-label={b.name}
    >
      <header>
        <input
          className="title-input"
          aria-label="Name"
          value={snapshot.name}
          onChange={(e) => update({ name: e.target.value })}
        />
        <Popover
          title="More"
          align="right"
          panel="menu"
          label={<Ellipsis size={17} />}
        >
          {(shut) => (
            <>
              <button
                className="row"
                onClick={() => {
                  shut();
                  window.dispatchEvent(
                    new CustomEvent("auto-lens", { detail: { box: b.id } }),
                  );
                }}
              >
                <Table2 size={15} />
                View data
              </button>
              {b.enabled && hasEffects(b) && (
                <button
                  className="row"
                  disabled={!!draft}
                  onClick={() => {
                    shut();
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
        <button title="Close editor" onClick={close}>
          <X size={17} />
        </button>
      </header>
      <section
        className="scroll"
        ref={(el) => {
          el?.toggleAttribute("inert", pending);
        }}
      >
        {draft && (
          <div className="line">
            <small>
              {draft.config_rev === b.config_rev
                ? "Unsaved draft"
                : "Edited elsewhere · older draft retained"}
            </small>
            <button
              onClick={() => {
                unsaved.delete(draftKey);
                set(null);
              }}
            >
              Discard draft
            </button>
          </div>
        )}
        {state?.state === 6 && detail?.summary.last_error && (
          <p role="alert">{detail.summary.last_error}</p>
        )}
        {b.app_id !== "asset_table" && (
          <Result
            b={b}
            state={state}
            files={current?.files || []}
            view={view}
          />
        )}
        <>
          <>
            {detail && b.app_id === "asset_table" && (
              <Assets
                detail={detail}
                config={cfg}
                update={change}
                reload={reload}
              />
            )}
            <datalist id="secrets">
              {secretList?.secrets.map((s: any) => (
                <option key={s.id} value={s.name} />
              ))}
            </datalist>
            <datalist id="vars">
              {[
                "{{inputs.query}}",
                "{{trigger.trace_id}}",
                "{{trigger.cause}}",
              ].map((v) => (
                <option key={v} value={v} />
              ))}
            </datalist>
            {b.app_id === "timer" && (
              <TimerSettings cfg={cfg} change={change} id={b.id} />
            )}
            {cfg.responses && (
              <details open>
                <summary>Sample readings saved on this computer</summary>
                {cfg.responses.map((batch: any, i: number) => (
                  <p key={i}>
                    {i + 1} ·{" "}
                    {batch
                      .map(
                        (x: any) =>
                          x.station +
                          " · " +
                          x.cm +
                          (typeof x.cm === "number" ? " cm" : ""),
                      )
                      .join(" / ")}
                  </p>
                ))}
              </details>
            )}
            {b.app_id === "publish_files" &&
              cfg.slots?.map((slot: any, i: number) => (
                <div key={i} className="line">
                  {["slot_name", "source_filter"].map((k, j) => (
                    <label key={k}>
                      {j ? "File to use" : "Published filename"}
                      <input
                        value={slot[k]}
                        onChange={(e) =>
                          change({
                            ...cfg,
                            slots: cfg.slots.map((x: any, n: number) =>
                              n === i ? { ...x, [k]: e.target.value } : x,
                            ),
                          })
                        }
                      />
                    </label>
                  ))}
                </div>
              ))}
            {Object.keys(cfg)
              .filter(
                (k) =>
                  [
                    "prompt",
                    "query",
                    "query_template",
                    "url",
                    "expression",
                    "output_filename",
                    "require_review",
                    "description",
                    "review",
                    "method",
                  ].includes(k) && !(cfg.responses && k === "url"),
              )
              .map(field)}
            {b.app_id === "transform_data" && (
              <>
                <button disabled={pending} onClick={previewTransform}>
                  Preview result
                </button>
                {preview && <pre>{preview}</pre>}
              </>
            )}
            <details>
              <summary>More settings</summary>
              <label>
                When several items arrive
                <select
                  value={snapshot.fan_in_policy}
                  onChange={(e) => update({ fan_in_policy: e.target.value })}
                >
                  <option value="fifo">Keep them in order</option>
                  <option value="coalesce">Use the latest</option>
                </select>
              </label>
              <details>
                <summary>Edit the full definition</summary>
                <Editor value={cfg} save={change} />
              </details>
            </details>
            {detail && ["input_form", "publish_files"].includes(b.app_id) && (
              <Links detail={detail} reload={reload} />
            )}
          </>
        </>
        <details
          onToggle={(e) => {
            if (e.target === e.currentTarget) showPast(e.currentTarget.open);
          }}
        >
          <summary>Past results</summary>
          <>
            {!cursor &&
              detail?.recent_runs.map(([r, a]: any) => (
                <details key={r.id}>
                  <summary>
                    {{
                      succeeded: "Worked",
                      failed: "Failed",
                      cancelled: "Stopped",
                      running: "Running",
                      queued: "Queued",
                    }[r.state as string] || r.state.replaceAll("_", " ")}{" "}
                    · {new Date(r.queued_at).toLocaleString()}
                  </summary>
                  {r.error_detail && <p>{r.error_detail}</p>}
                  {a && (
                    <small>
                      {(a.duration_us / 1e6).toFixed(2)} s
                      {a.tokens_in + a.tokens_out > 0 &&
                        ` · ${a.tokens_in + a.tokens_out} tokens · $${(a.cost_microusd / 1e6).toFixed(4)}`}
                    </small>
                  )}
                  <button
                    onClick={() =>
                      api(`executions/${r.id}/retry`, "POST")
                        .then(reload)
                        .catch(warn)
                    }
                  >
                    Run again with the same inputs
                  </button>
                </details>
              ))}
            <h3>Previous files</h3>
            {history?.generations.map((g: any) => (
              <details key={g.generation.id}>
                <summary>
                  #{g.generation.gen_seq} · {g.files.length} files
                </summary>
                {g.inputs.map((i: any) => (
                  <p key={i.ordinal}>Input · {i.edge_alias}</p>
                ))}
                <FileList files={g.files} view={view} />
              </details>
            ))}
            {cursor && <button onClick={() => page("")}>Newest</button>}
            {history?.generations.length === 12 && (
              <button
                onClick={() =>
                  page(
                    `&before_seq=${history.generations.at(-1).generation.gen_seq}`,
                  )
                }
              >
                Older
              </button>
            )}
          </>
        </details>
      </section>
      <footer>
        {!b.enabled && (
          <button
            disabled={!!draft || pending}
            onClick={() => enable(b).catch(warn)}
          >
            Turn on
          </button>
        )}
        {draft && (
          <button disabled={pending} onClick={() => commit()}>
            Save
          </button>
        )}
        {run && (
          <button
            onClick={() =>
              api(`executions/${run.id}/cancel`, "POST")
                .then(reload)
                .catch(warn)
            }
          >
            <Square size={12} /> Cancel
          </button>
        )}
        <button
          className="primary"
          disabled={pending || !b.enabled || (!!draft && !canSaveRun)}
          title={
            draft && !canSaveRun ? "Save changes before running" : undefined
          }
          onClick={() => commit(true)}
        >
          <Play size={13} />
          {run?.state === "waiting_human"
            ? "Review"
            : draft
              ? canSaveRun
                ? "Save & run"
                : "Save first"
              : "Run"}
        </button>
      </footer>
    </section>
  );
}

function TimerSettings({ cfg, change, id }: any) {
  const c = cfg.calendar;
  const time = c?.time || "08:00:00",
    split = time.split(":").map(Number);
  const min = split[0] * 60 + split[1];
  function setClock(n: number) {
    change({
      ...cfg,
      enabled: true,
      calendar: {
        ...c,
        time:
          String(Math.floor(n / 60)).padStart(2, "0") +
          ":" +
          String(n % 60).padStart(2, "0") +
          ":00",
      },
    });
  }
  return (
    <>
      <label>
        Repeat
        <select
          value={c ? "calendar" : "interval"}
          onChange={(e) => {
            if (c) {
              const { calendar, ...rest } = cfg;
              change({ ...rest, enabled: true, interval_seconds: 3600 });
            } else
              change({
                ...cfg,
                enabled: true,
                calendar: {
                  time,
                  zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
                  weekdays: [1, 2, 3, 4, 5],
                },
              });
          }}
        >
          <option value="calendar">At a time of day</option>
          <option value="interval">Every few seconds or minutes</option>
        </select>
      </label>
      {c ? (
        <>
          <div className="line">
            <Dial
              value={min}
              max={1440}
              caption={time.slice(0, 5)}
              onChange={setClock}
            />
            <label>
              Time
              <input
                type="time"
                value={time.slice(0, 5)}
                onChange={(e) => {
                  if (e.target.value)
                    change({
                      ...cfg,
                      enabled: true,
                      calendar: { ...c, time: e.target.value + ":00" },
                    });
                }}
              />
            </label>
            <label>
              Time zone
              <input
                value={c.zone}
                onChange={(e) =>
                  change({ ...cfg, calendar: { ...c, zone: e.target.value } })
                }
              />
            </label>
          </div>
          <div className="week">
            {"Mon Tue Wed Thu Fri Sat Sun".split(" ").map((x, i) => (
              <button
                key={x}
                aria-pressed={c.weekdays.includes(i + 1)}
                onClick={() =>
                  change({
                    ...cfg,
                    enabled: true,
                    calendar: {
                      ...c,
                      weekdays: c.weekdays.includes(i + 1)
                        ? c.weekdays.filter((d: number) => d !== i + 1)
                        : [...c.weekdays, i + 1].sort(),
                    },
                  })
                }
              >
                {x}
              </button>
            ))}
          </div>
        </>
      ) : (
        <div className="line">
          <Dial
            value={cfg.interval_seconds % 60 || 0}
            max={60}
            caption="sec"
            onChange={(v: number) =>
              change({ ...cfg, enabled: true, interval_seconds: v || 60 })
            }
          />
          <label>
            Seconds between ticks
            <input
              min="1"
              type="number"
              value={cfg.interval_seconds || 1}
              onChange={(e) =>
                change({
                  ...cfg,
                  enabled: true,
                  interval_seconds: +e.target.value,
                })
              }
            />
          </label>
        </div>
      )}
      <p>After changing a schedule, save it and turn the timer on.</p>
    </>
  );
}
