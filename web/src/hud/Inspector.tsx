import { useState, useEffect } from "react";
import { Play, X, Trash2, Plus, RotateCw, Link, Square } from "lucide-react";
import { api, states, useResource, warn } from "./client";
import { Assets, FileList } from "./Files";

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

export function Inspector({
  box: b,
  app,
  state,
  stream,
  close,
  open,
  engine,
  view,
}: any) {
  const [tab, show] = useState("Configure"),
    [tick, refresh] = useState(0),
    [pending, busy] = useState(false);
  const [draft, set] = useState<any>(null),
    [preview, output] = useState(""),
    [cursor, page] = useState("");
  const reload = () => refresh((n) => n + 1);
  const path = `boxes/${b.id}`,
    detail = useResource(path, tick),
    history = useResource(`${path}/generations?limit=12${cursor}`, tick);
  const secretList = useResource(`secrets?project_id=${b.project_id}`);
  const snapshot = draft || b,
    cfg = snapshot.config;
  useEffect(() => {
    reload();
    page("");
  }, [state?.state, b.config_rev, state?.gen_seq]);
  const update = (patch: any) => set({ ...snapshot, ...patch });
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
      let rev = b.config_rev;
      if (draft) {
        const res = await api(path, "PATCH", {
          expected_config_rev: draft.config_rev,
          name: draft.name,
          config: cfg,
          fan_in_policy: draft.fan_in_policy,
          enabled: draft.enabled,
        });
        rev = res.box.config_rev;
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
  function field(key: string) {
    const schema = props[key] || {},
      v = cfg[key],
      type = schema.type;
    if (key === "rows" && b.app_id === "asset_table") return null;
    const assign = (value: any) => change({ ...cfg, [key]: value });
    const label = schema.title || key.replaceAll("_", " ");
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
    <aside className="panel inspector">
      <header>
        <div>
          <small>
            {app?.name} / {states[state?.state || 0]}
          </small>
          <h2>{b.name}</h2>
        </div>
        <button title="Close inspector" onClick={close}>
          <X size={17} />
        </button>
      </header>
      <nav>
        {["Configure", "Stream", "Files", "History"].map((t) => (
          <button
            key={t}
            className={tab === t ? "active" : ""}
            onClick={() => {
              show(t);
              page("");
            }}
          >
            {t}
          </button>
        ))}
      </nav>
      <section className="scroll" key={tab}>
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
            {[...new Set([...Object.keys(cfg), ...Object.keys(props)])].map(
              field,
            )}
            {b.app_id === "transform_data" && (
              <>
                <button
                  onClick={() =>
                    api(path + "/preview", "POST", cfg)
                      .then((x) => output(x.output))
                      .catch(warn)
                  }
                >
                  Preview transform
                </button>
                {preview && <pre>{preview}</pre>}
              </>
            )}
            <details>
              <summary>Advanced</summary>
              <label>
                Fan-in
                <select
                  value={snapshot.fan_in_policy}
                  onChange={(e) => update({ fan_in_policy: e.target.value })}
                >
                  <option value="fifo">FIFO</option>
                  <option value="coalesce">Coalesce</option>
                </select>
              </label>
              <label>
                Enabled
                <input
                  type="checkbox"
                  checked={snapshot.enabled}
                  onChange={(e) => update({ enabled: e.target.checked })}
                />
              </label>
              <Editor value={cfg} save={change} />
            </details>
            {detail && ["input_form", "publish_files"].includes(b.app_id) && (
              <Links detail={detail} reload={reload} />
            )}
          </>
        )}
        {tab === "Stream" && (
          <>
            <progress value={state?.progress || 0} />
            <pre>{stream || "Waiting for output…"}</pre>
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
            <h3>Generations</h3>
            {history?.generations.map((g: any) => (
              <details key={g.generation.id}>
                <summary>
                  #{g.generation.gen_seq} · {g.files.length} files
                </summary>
                {g.inputs.map((i: any) => (
                  <p key={i.ordinal}>
                    {i.edge_alias} · {i.source_generation_id}
                  </p>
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
          disabled={pending}
          onClick={() => commit(true)}
        >
          <Play size={13} />
          {run?.state === "waiting_human"
            ? "Review"
            : draft
              ? "Save & run"
              : "Run"}
        </button>
      </footer>
    </aside>
  );
}
