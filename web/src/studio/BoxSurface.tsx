import { humanizeFieldLabel, type BoxSurface as Surface } from "./display";

/** Build a calm hairline SVG sparkline from numeric points. */
function Sparkline({ points }: { points: number[] }) {
  if (points.length < 2) return null;
  const w = 220;
  const h = 36;
  const pad = 2;
  const min = Math.min(...points);
  const max = Math.max(...points);
  const span = max - min || 1;
  const coords = points.map((p, i) => {
    const x = pad + (i / (points.length - 1)) * (w - pad * 2);
    const y = pad + (1 - (p - min) / span) * (h - pad * 2);
    return [x, y] as const;
  });
  const d = coords
    .map(([x, y], i) => `${i === 0 ? "M" : "L"} ${x.toFixed(1)} ${y.toFixed(1)}`)
    .join(" ");
  const last = coords[coords.length - 1];
  return (
    <svg className="node-spark" viewBox={`0 0 ${w} ${h}`} width="100%" height={h} aria-hidden>
      <path d={d} fill="none" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" strokeLinejoin="round" />
      <circle cx={last[0]} cy={last[1]} r="2.2" fill="currentColor" />
    </svg>
  );
}

/** Calm visual representation of a box's live data. */
export function BoxSurfaceView({ surface }: { surface: Surface }) {
  if (surface.kind === "empty") {
    return <div className="node-empty">{surface.hint}</div>;
  }

  if (surface.kind === "series") {
    return (
      <div className="node-series">
        <Sparkline points={surface.points} />
        <div className="series-meta">
          <span className="series-current reading-value">{surface.current}</span>
          <span className="series-range">
            {surface.min} – {surface.max}
          </span>
        </div>
      </div>
    );
  }

  if (surface.kind === "prose") {
    return (
      <div className="node-prose">
        <p>{surface.text}</p>
      </div>
    );
  }

  if (surface.kind === "form") {
    return (
      <div className="node-form-preview">
        {surface.fields.map((f) => (
          <div key={f.name} className="form-preview-row">
            <span className="form-preview-name">{humanizeFieldLabel(f.name)}</span>
            <span className="form-preview-value reading-value">{f.value}</span>
          </div>
        ))}
        {!surface.fields.length && <div className="node-empty">No fields yet</div>}
      </div>
    );
  }

  if (surface.kind === "bars") {
    return (
      <div className="node-bars">
        {surface.items.map((it) => (
          <div key={`${it.label}-${it.value}`} className="bar-row">
            <div className="bar-meta">
              <span className="bar-label">{it.label}</span>
              <span className="bar-value">{it.value}</span>
            </div>
            <div className="bar-track" aria-hidden>
              <div className="bar-fill" style={{ width: `${Math.round(it.ratio * 100)}%` }} />
            </div>
          </div>
        ))}
        {surface.totalItems > surface.items.length && (
          <div className="node-more">+{surface.totalItems - surface.items.length} more</div>
        )}
      </div>
    );
  }

  if (surface.kind === "links") {
    return (
      <div className="node-links">
        {surface.items.map((it, i) => (
          <div key={`${it.title}-${i}`} className="link-row">
            {it.url ? (
              <a
                href={it.url}
                target="_blank"
                rel="noreferrer"
                onPointerDown={(e) => e.stopPropagation()}
                onClick={(e) => e.stopPropagation()}
              >
                {it.title}
              </a>
            ) : (
              <span className="link-title">{it.title}</span>
            )}
            {it.meta && <span className="link-meta">{it.meta}</span>}
          </div>
        ))}
        {surface.totalItems > surface.items.length && (
          <div className="node-more">+{surface.totalItems - surface.items.length} more</div>
        )}
      </div>
    );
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
