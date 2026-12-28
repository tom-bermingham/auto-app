import { useEffect, useRef, useState } from "react";
import { DAYTIME_HOURS, humanizeFieldLabel, type BoxSurface as Surface } from "./display";

function formatCellPct(n: number): string {
  if (!Number.isFinite(n)) return "—";
  if (Number.isInteger(n)) return String(n);
  return n.toFixed(1).replace(/\.0$/, "");
}

/** Build a calm hairline SVG sparkline from numeric points, with optional hover inspect. */
function Sparkline({
  points,
  labels,
  hoverEnabled,
}: {
  points: number[];
  labels?: string[];
  hoverEnabled?: boolean;
}) {
  const [hover, setHover] = useState<number | null>(null);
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
  const hi = hover != null ? coords[hover] : null;

  const onMove = (e: React.PointerEvent<SVGSVGElement>) => {
    if (!hoverEnabled) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const x = ((e.clientX - rect.left) / rect.width) * w;
    let best = 0;
    let bestDist = Infinity;
    for (let i = 0; i < coords.length; i++) {
      const dist = Math.abs(coords[i][0] - x);
      if (dist < bestDist) {
        bestDist = dist;
        best = i;
      }
    }
    setHover(best);
  };

  return (
    <div className="spark-wrap">
      <svg
        className="node-spark"
        viewBox={`0 0 ${w} ${h}`}
        width="100%"
        height={h}
        aria-hidden
        onPointerMove={onMove}
        onPointerLeave={() => setHover(null)}
        style={hoverEnabled ? { pointerEvents: "auto", cursor: "crosshair" } : undefined}
      >
        <path
          d={d}
          fill="none"
          stroke="currentColor"
          strokeWidth="1.25"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        <circle cx={last[0]} cy={last[1]} r="2.2" fill="currentColor" />
        {hi && (
          <>
            <line
              x1={hi[0]}
              y1={pad}
              x2={hi[0]}
              y2={h - pad}
              stroke="currentColor"
              strokeOpacity="0.35"
              strokeWidth="1"
            />
            <circle cx={hi[0]} cy={hi[1]} r="2.6" fill="currentColor" />
          </>
        )}
      </svg>
      {hover != null && labels?.[hover] != null && (
        <div className="spark-hover-pill" aria-live="polite">
          {labels[hover]}
        </div>
      )}
    </div>
  );
}

/** Editable numeric field with quiet − / + steppers (no drag-to-scrub). */
function FormFieldEdit({
  name,
  value,
  numeric,
  raw,
  readOnly,
  onCommit,
}: {
  name: string;
  value: string;
  numeric?: boolean;
  raw?: number;
  readOnly?: boolean;
  onCommit?: (name: string, next: string | number) => void;
}) {
  const [draft, setDraft] = useState(value);
  const [editing, setEditing] = useState(false);
  const debounceRef = useRef<number | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!editing) setDraft(value);
  }, [value, editing]);

  useEffect(() => {
    return () => {
      if (debounceRef.current) window.clearTimeout(debounceRef.current);
    };
  }, []);

  const commit = (next: string | number) => {
    if (debounceRef.current) {
      window.clearTimeout(debounceRef.current);
      debounceRef.current = null;
    }
    onCommit?.(name, next);
  };

  const commitDraft = (text: string) => {
    if (numeric) {
      const n = Number(text);
      commit(Number.isFinite(n) ? n : raw ?? 0);
    } else {
      commit(text);
    }
  };

  const step = (dir: -1 | 1) => {
    const base = typeof raw === "number" && Number.isFinite(raw) ? raw : Number(draft) || 0;
    const next = Math.round((base + dir) * 1000) / 1000;
    setDraft(String(next));
    setEditing(false);
    commit(next);
  };

  const stopCardDrag = (e: React.PointerEvent) => {
    e.stopPropagation();
  };

  if (!numeric || !onCommit || readOnly) {
    return (
      <div className="form-preview-row">
        <span className="form-preview-name">{humanizeFieldLabel(name)}</span>
        <span className="form-preview-value reading-value">{value}</span>
      </div>
    );
  }

  return (
    <div
      className="form-preview-row is-editable"
      onPointerDown={stopCardDrag}
      onClick={(e) => e.stopPropagation()}
    >
      <span className="form-preview-name">{humanizeFieldLabel(name)}</span>
      <div className="form-stepper">
        <button
          type="button"
          className="form-step"
          aria-label={`Decrease ${humanizeFieldLabel(name)}`}
          onPointerDown={stopCardDrag}
          onClick={(e) => {
            e.stopPropagation();
            step(-1);
          }}
        >
          −
        </button>
        {editing ? (
          <input
            ref={inputRef}
            className="form-step-input reading-value"
            type="number"
            value={draft}
            onPointerDown={stopCardDrag}
            onChange={(e) => {
              const text = e.target.value;
              setDraft(text);
              if (debounceRef.current) window.clearTimeout(debounceRef.current);
              debounceRef.current = window.setTimeout(() => {
                commitDraft(text);
              }, 350);
            }}
            onBlur={() => {
              setEditing(false);
              commitDraft(draft);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                setEditing(false);
                commitDraft(draft);
                (e.target as HTMLInputElement).blur();
              } else if (e.key === "Escape") {
                setDraft(value);
                setEditing(false);
              }
            }}
          />
        ) : (
          <button
            type="button"
            className="form-step-value reading-value"
            onPointerDown={stopCardDrag}
            onClick={(e) => {
              e.stopPropagation();
              setEditing(true);
              window.setTimeout(() => inputRef.current?.select(), 0);
            }}
          >
            {value}
          </button>
        )}
        <button
          type="button"
          className="form-step"
          aria-label={`Increase ${humanizeFieldLabel(name)}`}
          onPointerDown={stopCardDrag}
          onClick={(e) => {
            e.stopPropagation();
            step(1);
          }}
        >
          +
        </button>
      </div>
    </div>
  );
}

function HourStripView({
  lit,
  windowLabel,
  summary,
}: {
  lit: string[];
  windowLabel: string;
  summary: string;
}) {
  const litSet = new Set(lit);
  return (
    <div className="node-hour-strip">
      <div className="hour-strip-head">
        <span className="hour-strip-window reading-value">{windowLabel}</span>
        <span className="hour-strip-summary">{summary}</span>
      </div>
      <div className="hour-strip-track" aria-hidden>
        {DAYTIME_HOURS.map((h) => (
          <span
            key={h}
            className={`hour-cell${litSet.has(h) ? " is-lit" : ""}`}
            title={h}
          />
        ))}
      </div>
      <div className="hour-strip-axis">
        <span>07:00</span>
        <span>13:00</span>
        <span>20:00</span>
      </div>
    </div>
  );
}

function AllocationBarView({
  items,
  totalLabel,
}: {
  items: { label: string; pct: number; value: string; color: string }[];
  totalLabel: string;
}) {
  const sum = items.reduce((s, it) => s + it.pct, 0) || 1;
  return (
    <div className="node-allocation">
      <div className="allocation-head">
        <span className="allocation-total reading-value">{totalLabel}</span>
      </div>
      <div className="allocation-stack" aria-hidden>
        {items.map((it) => (
          <span
            key={it.label}
            className="allocation-seg"
            style={{
              width: `${Math.max(2, (it.pct / sum) * 100)}%`,
              background: it.color,
            }}
            title={`${it.label} · ${it.value}`}
          />
        ))}
      </div>
      <div className="allocation-legend">
        {items.map((it) => {
          const pctOnly = `${formatCellPct(it.pct)}%`;
          return (
            <div key={it.label} className="allocation-legend-row" title={it.value}>
              <span className="allocation-swatch" style={{ background: it.color }} />
              <span className="allocation-label">{it.label}</span>
              <span className="allocation-pct">{pctOnly}</span>
            </div>
          );
        })}
      </div>
    </div>
  );
}

/** Calm visual representation of a box's live data. */
export function BoxSurfaceView({
  surface,
  readOnly,
  onFormCommit,
  seriesHover,
}: {
  surface: Surface;
  readOnly?: boolean;
  /** Commit one form field (name → value). Parent PATCHes config.values. */
  onFormCommit?: (name: string, next: string | number) => void;
  /** Enable hover crosshair on series curves (Hourly feed). */
  seriesHover?: boolean;
}) {
  if (surface.kind === "empty") {
    return <div className="node-empty">{surface.hint}</div>;
  }

  if (surface.kind === "series") {
    return (
      <div className="node-series">
        <Sparkline
          points={surface.points}
          labels={seriesHover ? surface.hoverPills ?? surface.labels : undefined}
          hoverEnabled={seriesHover}
        />
        <div className="series-meta">
          <span className="series-current reading-value">{surface.current}</span>
          <span className="series-range">
            {surface.min} – {surface.max}
          </span>
        </div>
      </div>
    );
  }

  if (surface.kind === "hour_strip") {
    return (
      <HourStripView
        lit={surface.lit}
        windowLabel={surface.windowLabel}
        summary={surface.summary}
      />
    );
  }

  if (surface.kind === "allocation") {
    return <AllocationBarView items={surface.items} totalLabel={surface.totalLabel} />;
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
      <div className={`node-form-preview${onFormCommit && !readOnly ? " is-live" : ""}`}>
        {surface.fields.map((f) => (
          <FormFieldEdit
            key={f.name}
            name={f.name}
            value={f.value}
            numeric={f.numeric}
            raw={f.raw}
            readOnly={readOnly}
            onCommit={onFormCommit}
          />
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
