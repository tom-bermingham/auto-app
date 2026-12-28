import { useEffect, useState } from "react";
import type { BoxNode, Edge, Inspect, PurposeDef } from "../api/types";
import { APP_CATALOG } from "../api/types";
import {
  exactView,
  formFieldValues,
  humanizeBoxTitle,
  humanizeFieldLabel,
  purposeOf,
  publicationLines,
  transformSummary,
} from "./display";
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

export function InlineEditor({
  box,
  inspect,
  readOnly,
  onClose,
  onPatch,
  onRun,
  onDelete,
  onDeleteEdge,
  onConnect,
  onOpenData,
  onChangePurpose,
}: {
  box: BoxNode;
  inspect: Inspect;
  readOnly: boolean;
  onClose: () => void;
  onPatch: (body: { name?: string; config?: Record<string, unknown> }) => Promise<void>;
  onRun: (body?: Record<string, unknown>) => Promise<void>;
  onDelete: () => Promise<void>;
  onDeleteEdge: (edgeId: string) => Promise<void>;
  onConnect: (body: {
    src_box_id: string;
    dst_box_id: string;
    alias: string;
    filename: string;
  }) => Promise<void>;
  onOpenData: () => void;
  onChangePurpose: (purpose: PurposeDef) => Promise<void>;
}) {
  const [name, setName] = useState(box.name);
  const [configText, setConfigText] = useState(() =>
    JSON.stringify(box.config ?? {}, null, 2),
  );
  const [configOpen, setConfigOpen] = useState(false);
  const [purposeOpen, setPurposeOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [alias, setAlias] = useState("in");
  const [filename, setFilename] = useState("");
  const [targetId, setTargetId] = useState("");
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
  const fieldDefs = Array.isArray(box.config?.fields)
    ? (box.config.fields as { name?: string; type?: string }[])
    : [];

  useEffect(() => {
    setName(box.name);
    setConfigText(JSON.stringify(box.config ?? {}, null, 2));
    setErr("");
    setConfigOpen(false);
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

  const edgesIn = inspect.edges.filter((e) => e.dst_box_id === box.id);
  const edgesOut = inspect.edges.filter((e) => e.src_box_id === box.id);
  const others = inspect.boxes.filter((b) => b.id !== box.id);

  const save = async () => {
    setBusy(true);
    setErr("");
    try {
      let config: Record<string, unknown> | undefined;
      try {
        config = JSON.parse(configText) as Record<string, unknown>;
      } catch {
        throw new Error("Settings must be valid JSON");
      }
      await onPatch({ name: name.trim() || box.name, config });
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const runForm = async () => {
    setBusy(true);
    setErr("");
    try {
      const body: Record<string, unknown> = { propagate: true };
      for (const def of fieldDefs) {
        const key = def.name;
        if (!key) continue;
        const raw = fields[key] ?? "";
        if (def.type === "number") {
          const n = Number(raw);
          body[key] = Number.isFinite(n) ? n : 0;
        } else {
          body[key] = raw;
        }
      }
      // Also include any extra keys present in the field map
      for (const [k, v] of Object.entries(fields)) {
        if (k in body) continue;
        const asNum = Number(v);
        body[k] = v !== "" && Number.isFinite(asNum) && /^-?\d+(\.\d+)?$/.test(v) ? asNum : v;
      }
      await onRun(body);
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="side-sheet-body"
      onPointerDown={(e) => e.stopPropagation()}
      role="dialog"
      aria-label={`Edit ${displayTitle}`}
    >
      <div className="side-sheet-head">
        <div>
          <span className="side-sheet-kicker">
            <PurposeIcon icon={purpose.icon} size={12} /> {purpose.label}
          </span>
          <h2>{displayTitle}</h2>
        </div>
        <button type="button" className="sheet-close" onClick={onClose}>
          Close
        </button>
      </div>

      <div className="side-sheet-scroll">
        <label>
          Name
          <input
            value={name}
            disabled={readOnly}
            onChange={(e) => setName(e.target.value)}
            onBlur={() => {
              if (!readOnly && name.trim() && name !== box.name)
                void onPatch({ name: name.trim() });
            }}
          />
        </label>

        <div className="sheet-section">
          <h3>Purpose</h3>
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
          {summary && <p className="sheet-summary">{summary}</p>}
        </div>

        {isForm && (
          <div className="sheet-section form-fields">
            <h3>{typeof box.config?.title === "string" ? box.config.title : "Fields"}</h3>
            {(fieldDefs.length
              ? fieldDefs
              : Object.keys(fields).map((name) => ({ name, type: "text" }))
            ).map((def) => {
              const key = def.name || "field";
              return (
                <label key={key}>
                  {humanizeFieldLabel(key)}
                  <input
                    type={def.type === "number" ? "number" : "text"}
                    value={fields[key] ?? ""}
                    disabled={readOnly}
                    onChange={(e) =>
                      setFields((prev) => ({ ...prev, [key]: e.target.value }))
                    }
                  />
                </label>
              );
            })}
            {!fieldDefs.length && !Object.keys(fields).length && (
              <p className="sheet-summary">No fields configured yet.</p>
            )}
          </div>
        )}

        <div className="sheet-section">
          <button
            type="button"
            className="section-toggle"
            onClick={() => setConfigOpen((v) => !v)}
          >
            Settings <span>{configOpen ? "−" : "+"}</span>
          </button>
          {configOpen && (
            <textarea
              className="mono"
              value={configText}
              disabled={readOnly}
              onChange={(e) => setConfigText(e.target.value)}
              spellCheck={false}
            />
          )}
        </div>

        {!readOnly && (
          <div className="row-actions">
            <button
              type="button"
              className="primary"
              disabled={busy}
              onClick={() => void save()}
            >
              Save
            </button>
            <button
              type="button"
              className="primary"
              disabled={busy}
              onClick={() => {
                if (isForm) {
                  void runForm();
                } else {
                  setBusy(true);
                  void onRun({ propagate: true }).finally(() => setBusy(false));
                }
              }}
            >
              Run
            </button>
            <button type="button" className="data-btn" disabled={busy} onClick={onOpenData}>
              Data · {exact.itemCount}
            </button>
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
        {readOnly && (
          <div className="row-actions">
            <button type="button" className="data-btn" onClick={onOpenData}>
              Data · {exact.itemCount}
            </button>
          </div>
        )}

        {box.execution?.error && <div className="err">{box.execution.error}</div>}

        <div className="sheet-section">
          <h3>Output</h3>
          <div className="outputs mono">
            {outputsDisplay(box, inspect.publications)}
          </div>
        </div>

        <div className="sheet-section">
          <h3>Connections</h3>
          <ul className="edge-list">
            {[...edgesIn, ...edgesOut].map((e: Edge) => {
              const inbound = e.dst_box_id === box.id;
              const other = inspect.boxes.find(
                (b) => b.id === (inbound ? e.src_box_id : e.dst_box_id),
              );
              return (
                <li key={e.id}>
                  <span>
                    {inbound ? "←" : "→"} {other?.name || "?"}{" "}
                    <span className="edge-meta">
                      {e.alias}
                      {e.filename ? ` · ${e.filename}` : ""}
                    </span>
                  </span>
                  {!readOnly && (
                    <button type="button" onClick={() => void onDeleteEdge(e.id)}>
                      Remove
                    </button>
                  )}
                </li>
              );
            })}
            {!edgesIn.length && !edgesOut.length && (
              <li className="empty">No connections</li>
            )}
          </ul>
        </div>

        {!readOnly && others.length > 0 && (
          <div className="sheet-section">
            <h3>Connect</h3>
            <label>
              Target
              <select value={targetId} onChange={(e) => setTargetId(e.target.value)}>
                <option value="">Select…</option>
                {others.map((b) => (
                  <option key={b.id} value={b.id}>
                    {b.name}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Alias
              <input value={alias} onChange={(e) => setAlias(e.target.value)} />
            </label>
            <label>
              Filename
              <input
                value={filename}
                onChange={(e) => setFilename(e.target.value)}
                placeholder="optional"
              />
            </label>
            <div className="row-actions">
              <button
                type="button"
                disabled={!targetId || !alias.trim() || busy}
                onClick={() =>
                  void onConnect({
                    src_box_id: box.id,
                    dst_box_id: targetId,
                    alias: alias.trim(),
                    filename: filename.trim(),
                  })
                }
              >
                Add connection
              </button>
            </div>
          </div>
        )}

        {err && <div className="err">{err}</div>}
      </div>
    </div>
  );
}
