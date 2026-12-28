import { useEffect, useRef, useState, type ReactNode } from "react";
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

function MetricView({ headline, subtitle }: { headline: string; subtitle: string }) {
  return (
    <div className="node-metric">
      <div className="metric-headline reading-value">{headline}</div>
      <div className="metric-subtitle">{subtitle}</div>
    </div>
  );
}

function ListTotalView({
  total,
  countLabel,
  rows,
  totalRows,
}: {
  total: string;
  countLabel: string;
  rows: {
    label: string;
    amount: string;
    cue?: string;
    cueTone?: "ok" | "warn" | "mute";
  }[];
  totalRows: number;
}) {
  return (
    <div className="node-list-total">
      <div className="list-total-head">
        <span className="list-total-sum reading-value">{total}</span>
        <span className="list-total-count">{countLabel}</span>
      </div>
      <div className="list-total-rows">
        {rows.map((row) => (
          <div key={`${row.label}-${row.amount}`} className="list-total-row">
            <div className="list-total-main">
              <span className="list-total-label" title={row.label}>
                {row.label}
              </span>
              {row.cue && (
                <span className={`list-total-cue is-${row.cueTone || "mute"}`}>
                  {row.cue}
                </span>
              )}
            </div>
            <span className="list-total-amount reading-value">{row.amount}</span>
          </div>
        ))}
      </div>
      {totalRows > rows.length && (
        <div className="node-more">+{totalRows - rows.length} more</div>
      )}
    </div>
  );
}

function HourStatusView({
  summary,
  hours,
}: {
  summary: string;
  hours: { hour: string; ok: boolean; hover?: string }[];
}) {
  const [hover, setHover] = useState<number | null>(null);
  return (
    <div className="node-hour-status">
      <div className="hour-status-summary">{summary}</div>
      <div className="hour-status-slots">
        {hours.map((h, i) => (
          <div
            key={h.hour}
            className={`hour-status-slot${h.ok ? " is-ok" : " is-bad"}`}
            title={h.hover || h.hour}
            onPointerEnter={() => setHover(i)}
            onPointerLeave={() => setHover(null)}
          >
            <span className="hour-status-dot" aria-hidden />
            <span className="hour-status-hour reading-value">{h.hour}</span>
            <span className="hour-status-label">{h.ok ? "OK" : "Not OK"}</span>
          </div>
        ))}
      </div>
      {hover != null && hours[hover]?.hover && (
        <div className="hour-status-hover" aria-live="polite">
          {hours[hover].hover}
        </div>
      )}
    </div>
  );
}

function TargetMarkView({
  summary,
  items,
  totalItems,
}: {
  summary: string;
  items: {
    label: string;
    valueLabel: string;
    targetLabel: string;
    ok: boolean;
    valueRatio: number;
    targetRatio: number;
  }[];
  totalItems: number;
}) {
  return (
    <div className="node-target-mark">
      <div className="target-mark-summary">{summary}</div>
      <div className="target-mark-rows">
        {items.map((it) => (
          <div
            key={`${it.label}-${it.valueLabel}`}
            className={`target-mark-row${it.ok ? " is-ok" : " is-bad"}`}
          >
            <div className="target-mark-meta">
              <span className="target-mark-label" title={it.label}>
                {it.label}
              </span>
              <span className="target-mark-values">
                <span className="target-mark-value reading-value">{it.valueLabel}</span>
                <span className="target-mark-target">{it.targetLabel}</span>
              </span>
            </div>
            <div className="target-mark-track" aria-hidden>
              <span
                className="target-mark-tick"
                style={{ left: `${Math.round(it.targetRatio * 100)}%` }}
              />
              <span
                className="target-mark-dot"
                style={{ left: `${Math.round(it.valueRatio * 100)}%` }}
              />
            </div>
          </div>
        ))}
      </div>
      {totalItems > items.length && (
        <div className="node-more">+{totalItems - items.length} more</div>
      )}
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
  let body: ReactNode = null;

  if (surface.kind === "empty") {
    body = <div className="node-empty">{surface.hint}</div>;
  } else if (surface.kind === "series") {
    body = (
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
  } else if (surface.kind === "hour_strip") {
    body = (
      <HourStripView
        lit={surface.lit}
        windowLabel={surface.windowLabel}
        summary={surface.summary}
      />
    );
  } else if (surface.kind === "hour_status") {
    body = <HourStatusView summary={surface.summary} hours={surface.hours} />;
  } else if (surface.kind === "allocation") {
    body = <AllocationBarView items={surface.items} totalLabel={surface.totalLabel} />;
  } else if (surface.kind === "metric") {
    body = <MetricView headline={surface.headline} subtitle={surface.subtitle} />;
  } else if (surface.kind === "list_total") {
    body = (
      <ListTotalView
        total={surface.total}
        countLabel={surface.countLabel}
        rows={surface.rows}
        totalRows={surface.totalRows}
      />
    );
  } else if (surface.kind === "target_mark") {
    body = (
      <TargetMarkView
        summary={surface.summary}
        items={surface.items}
        totalItems={surface.totalItems}
      />
    );
  } else if (surface.kind === "prose") {
    body = (
      <div className="node-prose">
        <p>{surface.text}</p>
      </div>
    );
  } else if (surface.kind === "form") {
    body = (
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
  } else if (surface.kind === "bars") {
    body = (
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
  } else if (surface.kind === "links") {
    body = (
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
  } else if (surface.kind === "table") {
    body = (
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
  } else if (surface.kind === "gauges") {
    body = (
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
  } else {
    body = (
      <div className="node-text">
        <pre>{surface.preview}</pre>
        {surface.itemCount > 1 && (
          <div className="node-more">{surface.itemCount} items</div>
        )}
      </div>
    );
  }

  if (!surface.displayNote) return body;
  return (
    <>
      <div className="display-mismatch-note">{surface.displayNote}</div>
      {body}
    </>
  );
}
