import { useEffect, useState } from "react";
import { humanizeFieldLabel, type ExactView } from "./display";

/** Complete, untruncated exact data — table and raw JSON. Monospace only for JSON. */
export function ExactDataModal({
  view,
  onClose,
}: {
  view: ExactView;
  onClose: () => void;
}) {
  const [tab, setTab] = useState<"table" | "json">(view.table ? "table" : "json");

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
          ) : (
            <pre className="exact-json mono">{view.json}</pre>
          )}
        </div>
      </div>
    </div>
  );
}
