import { useState, useEffect } from "react";
import { Play, X, Trash2, Plus, RotateCw, Link, Square } from "lucide-react";
import { api, states, useResource, warn } from "./client";
import { Assets, FileList } from "./Files";
import { Dial, hasEffects } from "../Instruments";

function Editor({ value, save }: { value: any; save: (v: any) => void }) {
  const [text, set] = useState(JSON.stringify(value, null, 2));
  useEffect(() => set(JSON.stringify(value, null, 2)), [value]);
  return (
    <>
      <textarea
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
      {detail.capabilities
        .filter((c: any) => !c.revoked_at)
        .map((c: any) => (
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
            <button
              title="Rotate link"
              onClick={() =>
                confirm("Replace this link?") &&
                update(`capabilities/${c.id}/rotate`)
              }
            >
              <RotateCw size={14} />
            </button>
            <button
              title="Revoke link"
              onClick={() =>
                confirm("Revoke this link?") &&
                update(`capabilities/${c.id}/revoke`)
              }
            >
              <Trash2 size={14} />
            </button>
          </div>
        ))}
    </>
  );
}

const unsaved = new Map<string, any>();
export function Inspector({
  initial,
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
  const [tab, show] = useState(initial || "Configure"),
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
      tab === "Files" || tab === "History"
        ? `${path}/generations?limit=${tab === "Files" ? 1 : 12}${cursor}`
        : "",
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
            rows={4}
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
        <h2>{b.name}</h2>
        <button title="Close editor" onClick={close}>
          <X size={17} />
        </button>
      </header>
      <nav>
        {["Configure", "Files", "History"].map((t, i) => (
          <button
            key={t}
            className={tab === t ? "active" : ""}
            onClick={() => {
              show(t);
              page("");
            }}
          >
            {["Edit", "Files", "Past results"][i]}
          </button>
        ))}
      </nav>
      <section
        className="scroll"
        key={tab}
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
        {tab === "Configure" && (
          <>
            <label>
              Name
              <input
                value={snapshot.name}
                onChange={(e) => update({ name: e.target.value })}
              />
            </label>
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
                  Preview transform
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
        )}
        {tab === "Files" && (
          <FileList
            key={current?.generation.id}
            files={current?.files || []}
            view={view}
          />
        )}
        {tab === "History" && (
          <>
            {!cursor &&
              detail?.recent_runs.map(([r, a]: any) => (
                <details key={r.id}>
                  <summary>
                    {r.state} · {new Date(r.queued_at).toLocaleString()}
                  </summary>
                  <p>{r.error_detail || r.trace_id}</p>
                  {a && (
                    <small>
                      {a.duration_us} µs · {a.tokens_in + a.tokens_out} tokens ·
                      ${(a.cost_microusd / 1e6).toFixed(5)}
                    </small>
                  )}
                  <button
                    onClick={() =>
                      api(`executions/${r.id}/retry`, "POST")
                        .then(reload)
                        .catch(warn)
                    }
                  >
                    Retry exact inputs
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
        )}
      </section>
      <footer>
        <button
          title="Delete box"
          onClick={() => {
            if (confirm(`Delete ${b.name}?`))
              engine.command({ op: "delete_box", box_id: b.id });
          }}
        >
          <Trash2 size={15} />
        </button>
        {(hasEffects(b) || !b.enabled) && (
          <button
            disabled={!!draft || pending}
            onClick={() => enable(b).catch(warn)}
          >
            {b.enabled ? "Turn off" : "Turn on"}
          </button>
        )}
        <button disabled={!draft || pending} onClick={() => commit()}>
          Save
        </button>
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
