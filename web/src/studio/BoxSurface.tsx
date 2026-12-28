import type { BoxSurface as Surface } from "./display";

/** Calm visual representation of a box's live data. */
export function BoxSurfaceView({ surface }: { surface: Surface }) {
  if (surface.kind === "empty") {
    return <div className="node-empty">{surface.hint}</div>;
  }

  if (surface.kind === "table") {
    return (
      <div className="node-table" role="table" aria-label="Preview">
        {surface.rows.map((row, i) => (
          <div key={i} className="node-table-row" role="row">
            <span className="cell id" role="cell">
              {row[0]}
            </span>
            <span className="cell name" role="cell">
              {row.length > 2 ? row.slice(1).join(" · ") : row[1] ?? ""}
            </span>
          </div>
        ))}
        {surface.totalRows > surface.rows.length && (
          <div className="node-more">+{surface.totalRows - surface.rows.length} more</div>
        )}
      </div>
    );
  }

  if (surface.kind === "gauges") {
    return (
      <div className="node-gauges">
        {surface.items.map((it) => (
          <div key={`${it.label}-${it.value}`} className="gauge-row">
            <div className="gauge-meta">
              <span className="gauge-label">{it.label}</span>
              <span className="gauge-value reading-value">{it.value}</span>
            </div>
            <div className="gauge-track" aria-hidden>
              <div className="gauge-fill" style={{ width: `${Math.round(it.ratio * 100)}%` }} />
            </div>
          </div>
        ))}
        {surface.totalItems > surface.items.length && (
          <div className="node-more">+{surface.totalItems - surface.items.length} more</div>
        )}
      </div>
    );
  }

  return (
    <div className="node-text">
      <pre>{surface.preview}</pre>
      {surface.itemCount > 1 && <div className="node-more">{surface.itemCount} items</div>}
    </div>
  );
}
