import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api/client";
import type { BoxHistoryEntry, BoxNode, Inspect, PurposeDef } from "../api/types";
import { APP_CATALOG } from "../api/types";
import {
  exactView,
  formConfigWithValues,
  formFieldValues,
  historySnapshotDiff,
  historySnapshotFields,
  humanizeBoxTitle,
  humanizeFieldLabel,
  mergeBoxHistoryEntries,
  purposeOf,
  publicationLines,
  shortTime,
  statusErrorPill,
  transformSummary,
  variationDelta,
} from "./display";
import { getSessionBoxHistory } from "./boxHistorySession";
import { PurposeIcon } from "./PurposeIcon";

function outputsDisplay(box: BoxNode, pubs: Inspect["publications"]): string {
  const raw = box.outputs ?? {};
  const empty =
    !raw ||
    (typeof raw === "object" && !Array.isArray(raw) && Object.keys(raw).length === 0);
  if (box.app_id === "publish_files" && empty) {
    const lines = publicationLines(box, pubs);
    if (lines.length) {
      return lines.map((p) => p.lines.join("\n")).join("\n");
    }
  }
  if (box.value != null) {
    return JSON.stringify(
      { value: box.value, last_good_value: box.last_good_value ?? null, outputs: raw },
      null,
      2,
    );
  }
  return JSON.stringify(raw, null, 2);
}

function cfgStr(config: Record<string, unknown>, key: string, fallback = ""): string {
  const v = config[key];
  return typeof v === "string" ? v : fallback;
}

function cfgNum(config: Record<string, unknown>, key: string, fallback = 0): number {
  const v = config[key];
  return typeof v === "number" && Number.isFinite(v) ? v : fallback;
}

/** Plain-English structured settings per app_id; raw JSON stays in Advanced. */
function StructuredSettings({
  box,
  readOnly,
  onPatchConfig,
}: {
  box: BoxNode;
  readOnly: boolean;
  onPatchConfig: (config: Record<string, unknown>) => Promise<void>;
}) {
  const config = box.config ?? {};
  const [url, setUrl] = useState(() => cfgStr(config, "url"));
  const [extractPath, setExtractPath] = useState(() => cfgStr(config, "extract_path"));
  const [prompt, setPrompt] = useState(() =>
    cfgStr(config, "user_prompt_template") || cfgStr(config, "prompt"),
  );
  const [model, setModel] = useState(() => cfgStr(config, "model", "openrouter/auto"));
  const [query, setQuery] = useState(() =>
    cfgStr(config, "query_template") || cfgStr(config, "query"),
  );
  const [interval, setIntervalSec] = useState(() =>
    String(cfgNum(config, "interval_sec", 60)),
  );

  useEffect(() => {
    const c = box.config ?? {};
    setUrl(cfgStr(c, "url"));
    setExtractPath(cfgStr(c, "extract_path"));
    setPrompt(cfgStr(c, "user_prompt_template") || cfgStr(c, "prompt"));
    setModel(cfgStr(c, "model", "openrouter/auto"));
    setQuery(cfgStr(c, "query_template") || cfgStr(c, "query"));
    setIntervalSec(String(cfgNum(c, "interval_sec", 60)));
  }, [box.id, box.config]);

  const patch = (partial: Record<string, unknown>) => {
    if (readOnly) return;
    void onPatchConfig({ ...(box.config ?? {}), ...partial });
  };

  if (box.app_id === "fetch_data") {
    return (
      <div className="structured-settings">
        <label>
          URL
          <input
            value={url}
            disabled={readOnly}
            onChange={(e) => setUrl(e.target.value)}
            onBlur={() => {
              if (url !== cfgStr(config, "url")) patch({ url });
            }}
          />
        </label>
        <label>
          Extract path
          <input
            value={extractPath}
            disabled={readOnly}
            placeholder="hourly, rates, hits…"
            onChange={(e) => setExtractPath(e.target.value)}
            onBlur={() => {
              if (extractPath !== cfgStr(config, "extract_path")) {
                patch({ extract_path: extractPath });
              }
            }}
          />
        </label>
      </div>
    );
  }

  if (box.app_id === "ai_prompt") {
    return (
      <div className="structured-settings">
        <label>
          Prompt
          <textarea
            value={prompt}
            disabled={readOnly}
            rows={4}
            onChange={(e) => setPrompt(e.target.value)}
            onBlur={() => {
              if (prompt !== cfgStr(config, "user_prompt_template")) {
                patch({ user_prompt_template: prompt });
              }
            }}
          />
        </label>
        <label>
          Model
          <input
            value={model}
            disabled={readOnly}
            onChange={(e) => setModel(e.target.value)}
            onBlur={() => {
              if (model !== cfgStr(config, "model", "openrouter/auto")) {
                patch({ model });
              }
            }}
          />
        </label>
      </div>
    );
  }

  if (box.app_id === "ai_search") {
    return (
      <div className="structured-settings">
        <label>
          Query
          <input
            value={query}
            disabled={readOnly}
            onChange={(e) => setQuery(e.target.value)}
            onBlur={() => {
              if (query !== (cfgStr(config, "query_template") || cfgStr(config, "query"))) {
                patch({ query_template: query });
              }
            }}
          />
        </label>
      </div>
    );
  }

  if (box.app_id === "timer") {
    return (
      <div className="structured-settings">
        <label>
          Interval (seconds)
          <input
            type="number"
            value={interval}
            disabled={readOnly}
            onChange={(e) => setIntervalSec(e.target.value)}
            onBlur={() => {
              const n = Number(interval);
              const next = Number.isFinite(n) && n > 0 ? n : 60;
              if (next !== cfgNum(config, "interval_sec", 60)) {
                patch({ interval_sec: next });
              }
            }}
          />
        </label>
      </div>
    );
  }

  if (box.app_id === "transform_data") {
    const summary = transformSummary(box);
    const filter = cfgStr(config, "filter");
    const fields = Array.isArray(config.fields)
      ? (config.fields as unknown[]).map(String).join(", ")
      : "";
    const sort = cfgStr(config, "sort");
    const limit = config.limit != null ? String(config.limit) : "";
    const expr = cfgStr(config, "expression");
    return (
      <div className="structured-settings">
        {summary && <p className="sheet-summary">{summary}</p>}
        {filter && (
          <label>
            Keep rows where
            <input value={filter} disabled readOnly />
          </label>
        )}
        {fields && (
          <label>
            Fields
            <input value={fields} disabled readOnly />
          </label>
        )}
        {(sort || limit) && (
          <label>
            Sort / limit
            <input
              value={[sort, limit ? `limit ${limit}` : ""].filter(Boolean).join(" · ")}
              disabled
              readOnly
            />
          </label>
        )}
        {expr && !filter && (
          <label>
            Expression
            <input value={expr} disabled readOnly />
          </label>
        )}
        {!filter && !fields && !expr && config.mode === "fx_allocation" && (
          <p className="sheet-summary">Holdings × live rates → share of portfolio</p>
        )}
      </div>
    );
  }

  return null;
}

function HistoryList({
  entries,
  loading,
  err,
}: {
  entries: BoxHistoryEntry[];
  loading: boolean;
  err: string;
}) {
  const [openKey, setOpenKey] = useState<string | null>(null);
  if (loading) return <p className="sheet-summary">Loading history…</p>;
  if (err) return <div className="err">{err}</div>;
  if (!entries.length) return <p className="sheet-summary">No earlier snapshots yet.</p>;
  return (
    <ul className="box-history-list">
      {entries.map((e, index) => {
        const older = entries[index + 1]?.value;
        const diff = e.error?.trim()
          ? e.error.trim()
          : historySnapshotDiff(e.value, older);
        const fields = historySnapshotFields(e.value);
        const status =
          e.status === "succeeded" || e.status === "ok"
            ? "ok"
            : e.status === "error" || e.status === "failed"
              ? "fail"
              : "idle";
        const key = `${e.seq}-${e.timestamp}`;
        const expanded = openKey === key;
        return (
          <li key={key} className={`box-history-item status-${status}${expanded ? " is-open" : ""}`}>
            <button
              type="button"
              className="box-history-row"
              aria-expanded={expanded}
              onClick={() => setOpenKey((cur) => (cur === key ? null : key))}
            >
              <div className="box-history-meta">
                <span className="box-history-time">
                  {e.timestamp ? shortTime(e.timestamp) : `seq ${e.seq}`}
                </span>
                <span className="box-history-status">
                  {status === "fail" ? "Couldn't update" : status === "ok" ? "Updated" : e.status}
                </span>
              </div>
              <div className="box-history-preview">{diff}</div>
            </button>
            {expanded && fields.length > 0 && (
              <dl className="box-history-detail">
                {fields.map((f) => (
                  <div key={f.label} className="box-history-detail-row">
                    <dt>{f.label}</dt>
                    <dd>{f.value}</dd>
                  </div>
                ))}
              </dl>
            )}
          </li>
        );
      })}
    </ul>
  );
}

export function InlineEditor({
  box,
  inspect,
  projectId,
  readOnly,
  onClose,
  onPatch,
  onRun,
  onDelete,
  onDuplicate,
  onOpenData,
  onChangePurpose,
}: {
  box: BoxNode;
  inspect: Inspect;
  projectId: string;
  readOnly: boolean;
  onClose: () => void;
  onPatch: (body: {
    name?: string;
    config?: Record<string, unknown>;
    auto_propagate?: boolean;
  }) => Promise<void>;
  onRun: (body?: Record<string, unknown>) => Promise<void>;
  onDelete: () => Promise<void>;
  onDuplicate: () => Promise<void>;
  onOpenData: () => void;
  onChangePurpose: (purpose: PurposeDef) => Promise<void>;
}) {
  const [name, setName] = useState(box.name);
  const [configText, setConfigText] = useState(() =>
    JSON.stringify(box.config ?? {}, null, 2),
  );
  const [settingsOpen, setSettingsOpen] = useState(true);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [rawOpen, setRawOpen] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [purposeOpen, setPurposeOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [histEntries, setHistEntries] = useState<BoxHistoryEntry[]>([]);
  const [histLoading, setHistLoading] = useState(false);
  const [histErr, setHistErr] = useState("");
  const formDebounce = useRef<number | null>(null);
  const [fields, setFields] = useState<Record<string, string>>(() => {
    const vals = formFieldValues(box);
    return Object.fromEntries(
      Object.entries(vals).map(([k, v]) => [k, String(v)]),
    );
  });

  const purpose = purposeOf(box.app_id);
  const exact = exactView(box, inspect.publications);
  const summary = transformSummary(box);
  const displayTitle = humanizeBoxTitle(box.name);
  const isForm = box.app_id === "input_form";
  const delta = variationDelta(box, inspect.boxes, inspect.publications);
  const fieldDefs = Array.isArray(box.config?.fields)
    ? (box.config.fields as { name?: string; type?: string }[])
    : [];
  const hasStructured =
    box.app_id === "fetch_data" ||
    box.app_id === "ai_prompt" ||
    box.app_id === "ai_search" ||
    box.app_id === "timer" ||
    box.app_id === "transform_data";

  useEffect(() => {
    setName(box.name);
    setConfigText(JSON.stringify(box.config ?? {}, null, 2));
    setErr("");
    setPurposeOpen(false);
    const vals = formFieldValues(box);
    setFields(
      Object.fromEntries(Object.entries(vals).map(([k, v]) => [k, String(v)])),
    );
  }, [box.id, box.name, box.config, box.app_id, box.value, box.outputs]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  useEffect(() => {
    return () => {
      if (formDebounce.current) window.clearTimeout(formDebounce.current);
    };
  }, []);

  const boxUpdatedAt = useMemo(() => {
    return inspect.publications
      .filter((p) => p.box_id === box.id)
      .reduce((m, p) => Math.max(m, p.updated_at_ms || 0), 0);
  }, [inspect.publications, box.id]);

  const valueFingerprint = useMemo(() => {
    try {
      return JSON.stringify(box.value ?? null);
    } catch {
      return String(box.value);
    }
  }, [box.value]);

  const loadHistory = async () => {
    setHistLoading(true);
    setHistErr("");
    try {
      const hist = await api.boxHistory(projectId, box.id, 25);
      setHistEntries(
        mergeBoxHistoryEntries(hist.entries || [], getSessionBoxHistory(box.id)),
      );
    } catch (e) {
      // Still surface the in-session trail when the server history call fails.
      const merged = mergeBoxHistoryEntries([], getSessionBoxHistory(box.id));
      setHistEntries(merged);
      if (!merged.length) {
        setHistErr(e instanceof Error ? e.message : String(e));
      }
    } finally {
      setHistLoading(false);
    }
  };

  // Refetch whenever the selected box's value or publication clock changes —
  // not only when selectedBoxId changes — so reactive downstream recomputes
  // show up in History immediately.
  useEffect(() => {
    if (!historyOpen) return;
    void loadHistory();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [historyOpen, box.id, projectId, valueFingerprint, boxUpdatedAt]);

  const saveAdvancedJson = async () => {
    setBusy(true);
    setErr("");
    try {
      let config: Record<string, unknown>;
      try {
        config = JSON.parse(configText) as Record<string, unknown>;
      } catch {
        throw new Error(
          "These settings couldn't be read. Check the punctuation and try again.",
        );
      }
      await onPatch({ name: name.trim() || box.name, config });
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const patchFormValues = (nextFields: Record<string, string>, immediate: boolean) => {
    const values: Record<string, string | number> = {};
    for (const def of fieldDefs) {
      const key = def.name;
      if (!key) continue;
      const raw = nextFields[key] ?? "";
      if (def.type === "number") {
        const n = Number(raw);
        values[key] = Number.isFinite(n) ? n : 0;
      } else {
        values[key] = raw;
      }
    }
    for (const [k, v] of Object.entries(nextFields)) {
      if (k in values) continue;
      const asNum = Number(v);
      values[k] =
        v !== "" && Number.isFinite(asNum) && /^-?\d+(\.\d+)?$/.test(v) ? asNum : v;
    }
    const config = formConfigWithValues(box, values);
    const run = () => {
      void onPatch({ config, auto_propagate: true }).catch((e) =>
        setErr(e instanceof Error ? e.message : String(e)),
      );
    };
    if (formDebounce.current) window.clearTimeout(formDebounce.current);
    if (immediate) run();
    else formDebounce.current = window.setTimeout(run, 350);
  };

  return (
    <div
      className="side-sheet-body"
      onPointerDown={(e) => e.stopPropagation()}
      role="dialog"
      aria-label={`Edit ${displayTitle}`}
    >
      <div className="side-sheet-head">
        <div className="side-sheet-title">
          <h2>{displayTitle}</h2>
          {delta && <p className="variation-delta">{delta}</p>}
        </div>
        <button type="button" className="sheet-close" onClick={onClose}>
          Close
        </button>
      </div>

      <div className="side-sheet-scroll">
        <div className="sheet-section sheet-section-first">
          <button
            type="button"
            className="purpose-current"
            disabled={readOnly}
            onClick={() => setPurposeOpen((v) => !v)}
          >
            <PurposeIcon icon={purpose.icon} />
            <span>
              <strong>{purpose.label}</strong>
              <em>{purpose.hint}</em>
            </span>
          </button>
          {purposeOpen && !readOnly && (
            <div className="purpose-sheet-grid">
              {APP_CATALOG.map((app) => (
                <button
                  key={app.id}
                  type="button"
                  className={app.id === box.app_id ? "is-on" : ""}
                  onClick={() => {
                    setPurposeOpen(false);
                    if (app.id === box.app_id) return;
                    setBusy(true);
                    void onChangePurpose(app)
                      .catch((e) => setErr(e instanceof Error ? e.message : String(e)))
                      .finally(() => setBusy(false));
                  }}
                >
                  <PurposeIcon icon={app.icon} />
                  <span>
                    <strong>{app.label}</strong>
                    <em>{app.hint}</em>
                  </span>
                </button>
              ))}
            </div>
          )}
          {summary && box.app_id !== "transform_data" && (
            <p className="sheet-summary">{summary}</p>
          )}
          {(() => {
            const errPill = statusErrorPill(box);
            return (
              <>
                {errPill && (
                  <div className="status-error-block">
                    <div className="status-pill is-error">{errPill.pill}</div>
                    {errPill.detail && (
                      <p className="status-error-detail">{errPill.detail}</p>
                    )}
                  </div>
                )}
                {box.stale && (
                  <button
                    type="button"
                    className="status-pill is-stale"
                    disabled={readOnly || busy}
                    onClick={() => {
                      setBusy(true);
                      void onRun({ propagate: true }).finally(() => setBusy(false));
                    }}
                  >
                    Out of date · Refresh
                  </button>
                )}
              </>
            );
          })()}
        </div>

        {isForm && (
          <div className="sheet-section form-fields">
            <h3>{typeof box.config?.title === "string" ? box.config.title : "Fields"}</h3>
            {(fieldDefs.length
              ? fieldDefs
              : Object.keys(fields).map((n) => ({ name: n, type: "text" as const }))
            ).map((def) => {
              const key = def.name || "field";
              const isNum = def.type === "number";
              return (
                <label key={key}>
                  {humanizeFieldLabel(key)}
                  <div className={isNum ? "form-stepper sheet-stepper" : undefined}>
                    {isNum && !readOnly && (
                      <button
                        type="button"
                        className="form-step"
                        aria-label={`Decrease ${humanizeFieldLabel(key)}`}
                        onClick={() => {
                          const cur = Number(fields[key]) || 0;
                          const next = Math.round((cur - 1) * 1000) / 1000;
                          const nextFields = { ...fields, [key]: String(next) };
                          setFields(nextFields);
                          patchFormValues(nextFields, true);
                        }}
                      >
                        −
                      </button>
                    )}
                    <input
                      type={isNum ? "number" : "text"}
                      value={fields[key] ?? ""}
                      disabled={readOnly}
                      onChange={(e) => {
                        const nextFields = { ...fields, [key]: e.target.value };
                        setFields(nextFields);
                        patchFormValues(nextFields, false);
                      }}
                      onBlur={() => patchFormValues(fields, true)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          e.preventDefault();
                          patchFormValues(fields, true);
                          (e.target as HTMLInputElement).blur();
                        }
                      }}
                    />
                    {isNum && !readOnly && (
                      <button
                        type="button"
                        className="form-step"
                        aria-label={`Increase ${humanizeFieldLabel(key)}`}
                        onClick={() => {
                          const cur = Number(fields[key]) || 0;
                          const next = Math.round((cur + 1) * 1000) / 1000;
                          const nextFields = { ...fields, [key]: String(next) };
                          setFields(nextFields);
                          patchFormValues(nextFields, true);
                        }}
                      >
                        +
                      </button>
                    )}
                  </div>
                </label>
              );
            })}
            {!fieldDefs.length && !Object.keys(fields).length && (
              <p className="sheet-summary">No fields configured yet.</p>
            )}
          </div>
        )}

        <div className="row-actions sheet-primary-actions">
          {!readOnly && (
            <button
              type="button"
              className="primary"
              disabled={busy}
              onClick={() => {
                setBusy(true);
                void onRun({ propagate: true }).finally(() => setBusy(false));
              }}
            >
              Refresh
            </button>
          )}
          {!readOnly && (
            <button
              type="button"
              className="ghost-btn sheet-dup"
              disabled={busy}
              onClick={() => {
                setBusy(true);
                void onDuplicate()
                  .catch((e) => setErr(e instanceof Error ? e.message : String(e)))
                  .finally(() => setBusy(false));
              }}
            >
              Duplicate
            </button>
          )}
          <button type="button" className="data-btn" disabled={busy} onClick={onOpenData}>
            Data · {exact.itemCount}
          </button>
        </div>

        {err && <div className="err">{err}</div>}

        <div className="sheet-section">
          <button
            type="button"
            className="section-toggle"
            onClick={() => setSettingsOpen((v) => !v)}
          >
            Settings <span>{settingsOpen ? "−" : "+"}</span>
          </button>
          {settingsOpen && (
            <>
              <label>
                Name
                <input
                  value={name}
                  disabled={readOnly}
                  onChange={(e) => setName(e.target.value)}
                  onBlur={() => {
                    if (!readOnly && name.trim() && name !== box.name) {
                      void onPatch({ name: name.trim() });
                    }
                  }}
                />
              </label>
              {hasStructured && (
                <StructuredSettings
                  box={box}
                  readOnly={readOnly}
                  onPatchConfig={async (config) => {
                    setBusy(true);
                    setErr("");
                    try {
                      await onPatch({ config, auto_propagate: true });
                      setConfigText(JSON.stringify(config, null, 2));
                    } catch (e) {
                      setErr(e instanceof Error ? e.message : String(e));
                    } finally {
                      setBusy(false);
                    }
                  }}
                />
              )}
              <button
                type="button"
                className="section-toggle nested-toggle"
                onClick={() => setAdvancedOpen((v) => !v)}
              >
                Advanced JSON <span>{advancedOpen ? "−" : "+"}</span>
              </button>
              {advancedOpen && (
                <>
                  <textarea
                    className="mono"
                    value={configText}
                    disabled={readOnly}
                    onChange={(e) => setConfigText(e.target.value)}
                    spellCheck={false}
                  />
                  {!readOnly && (
                    <div className="row-actions">
                      <button
                        type="button"
                        className="primary"
                        disabled={busy}
                        onClick={() => void saveAdvancedJson()}
                      >
                        Save settings
                      </button>
                    </div>
                  )}
                </>
              )}
              {!readOnly && (
                <div className="row-actions">
                  <button
                    type="button"
                    className="danger"
                    disabled={busy}
                    onClick={() => {
                      if (confirm(`Delete “${displayTitle}”?`)) void onDelete();
                    }}
                  >
                    Delete
                  </button>
                </div>
              )}
            </>
          )}
        </div>

        <div className="sheet-section">
          <button
            type="button"
            className="section-toggle"
            onClick={() => setHistoryOpen((v) => !v)}
          >
            History <span>{historyOpen ? "−" : "+"}</span>
          </button>
          {historyOpen && (
            <HistoryList entries={histEntries} loading={histLoading} err={histErr} />
          )}
        </div>

        <div className="sheet-section">
          <button
            type="button"
            className="section-toggle"
            onClick={() => setRawOpen((v) => !v)}
          >
            Raw JSON <span>{rawOpen ? "−" : "+"}</span>
          </button>
          {rawOpen && (
            <div className="outputs mono">{outputsDisplay(box, inspect.publications)}</div>
          )}
        </div>
      </div>
    </div>
  );
}
