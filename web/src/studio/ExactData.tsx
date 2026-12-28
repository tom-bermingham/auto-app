import { useEffect, useState } from "react";
import { api } from "../api/client";
import type { BoxHistoryEntry } from "../api/types";
import {
  historySnapshotDiff,
  historySnapshotFields,
  humanizeFieldLabel,
  mergeBoxHistoryEntries,
  shortTime,
  type ExactView,
} from "./display";
import { getSessionBoxHistory } from "./boxHistorySession";

/** Complete, untruncated exact data — table, history, and raw JSON. */
export function ExactDataModal({
  view,
  projectId,
  boxId,
  valueFingerprint,
  updatedAt,
  onClose,
}: {
  view: ExactView;
  projectId: string;
  boxId: string;
  /** Changes when the live box value changes — triggers history refetch. */
  valueFingerprint?: string;
  /** Publication / box clock — triggers history refetch on reactive updates. */
  updatedAt?: number;
  onClose: () => void;
}) {
  const [tab, setTab] = useState<"table" | "history" | "json">(
    view.table ? "table" : "json",
  );
  const [entries, setEntries] = useState<BoxHistoryEntry[]>([]);
  const [histLoading, setHistLoading] = useState(false);
  const [histErr, setHistErr] = useState("");
  const [openKey, setOpenKey] = useState<string | null>(null);

  useEffect(() => {
    setTab(view.table ? "table" : "json");
  }, [view.title, view.table]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  useEffect(() => {
    if (tab !== "history") return;
    let cancelled = false;
    setHistLoading(true);
    setHistErr("");
    void api
      .boxHistory(projectId, boxId, 25)
      .then((h) => {
        if (!cancelled) {
          setEntries(
            mergeBoxHistoryEntries(h.entries || [], getSessionBoxHistory(boxId)),
          );
        }
      })
      .catch((e) => {
        if (!cancelled) {
          const merged = mergeBoxHistoryEntries([], getSessionBoxHistory(boxId));
          setEntries(merged);
          if (!merged.length) {
            setHistErr(e instanceof Error ? e.message : String(e));
          }
        }
      })
      .finally(() => {
        if (!cancelled) setHistLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [tab, projectId, boxId, valueFingerprint, updatedAt]);

  const countLabel =
    view.itemCount === 1 ? "1 item" : `${view.itemCount} items`;

  return (
    <div className="exact-overlay" role="dialog" aria-label={`Data for ${view.title}`}>
      <button type="button" className="exact-backdrop" aria-label="Close" onClick={onClose} />
      <div className="exact-panel" onPointerDown={(e) => e.stopPropagation()}>
        <header className="exact-head">
          <div>
            <h2>{view.title}</h2>
            <p className="exact-count">{countLabel}</p>
          </div>
          <button type="button" className="sheet-close" onClick={onClose}>
            Close
          </button>
        </header>
        <div className="exact-tabs">
          {view.table && (
            <button
              type="button"
              className={tab === "table" ? "is-on" : ""}
              onClick={() => setTab("table")}
            >
              Table
            </button>
          )}
          <button
            type="button"
            className={tab === "history" ? "is-on" : ""}
            onClick={() => setTab("history")}
          >
            History
          </button>
          <button
            type="button"
            className={tab === "json" ? "is-on" : ""}
            onClick={() => setTab("json")}
          >
            Raw JSON
          </button>
        </div>
        <div className="exact-body">
          {tab === "table" && view.table ? (
            <div className="exact-table-wrap">
              <table className="exact-table">
                <thead>
                  <tr>
                    {view.table.columns.map((c) => (
                      <th key={c}>{humanizeFieldLabel(c)}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {view.table.rows.map((row, i) => (
                    <tr key={i}>
                      {row.map((cell, j) => (
                        <td key={j}>{cell}</td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : tab === "history" ? (
            <div className="exact-history">
              {histLoading && <p className="sheet-summary">Loading history…</p>}
              {histErr && <div className="err">{histErr}</div>}
              {!histLoading && !histErr && !entries.length && (
                <p className="sheet-summary">No earlier snapshots yet.</p>
              )}
              <ul className="box-history-list">
                {entries.map((e, index) => {
                  const older = entries[index + 1]?.value;
                  const diff = e.error?.trim()
                    ? e.error.trim()
                    : historySnapshotDiff(e.value, older);
                  const fields = historySnapshotFields(e.value);
                  const key = `${e.seq}-${e.timestamp}`;
                  const expanded = openKey === key;
                  return (
                    <li
                      key={key}
                      className={`box-history-item${expanded ? " is-open" : ""}`}
                    >
                      <button
                        type="button"
                        className="box-history-row"
                        aria-expanded={expanded}
                        onClick={() =>
                          setOpenKey((cur) => (cur === key ? null : key))
                        }
                      >
                        <div className="box-history-meta">
                          <span className="box-history-time">
                            {e.timestamp ? shortTime(e.timestamp) : `seq ${e.seq}`}
                          </span>
                          <span className="box-history-status">{e.status || "—"}</span>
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
            </div>
          ) : (
            <pre className="exact-json mono">{view.json}</pre>
          )}
        </div>
      </div>
    </div>
  );
}
