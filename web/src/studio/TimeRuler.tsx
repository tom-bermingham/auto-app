import { useMemo, useRef } from "react";
import type { HistoryEvent } from "../api/types";
import { shortTime } from "./display";

function seqOf(cursor: string): number {
  const m = /^main@(\d+)$/.exec(cursor);
  return m ? Number(m[1]) : 0;
}

function eventSummary(ev: HistoryEvent | undefined, fallback: string): string {
  if (!ev) return fallback;
  let msg = (ev.message || "").replace(/\s+/g, " ").trim();
  if (!msg) {
    msg = (ev.kind || "").replace(/[._]/g, " ").replace(/\s+/g, " ").trim();
  }
  // Prefer a short instrument-oriented summary when the engine error is long.
  if (/non-numeric|offline/i.test(msg)) {
    msg = "Convert failed";
  } else if (/^Ran /i.test(msg)) {
    /* keep */
  } else if (ev.kind === "box.failed") {
    msg = "Convert failed";
  }
  return msg ? `${ev.cursor} · ${msg}` : ev.cursor;
}

export function TimeRuler({
  events,
  liveCursor,
  viewCursor,
  onScrub,
  onLive,
}: {
  events: HistoryEvent[];
  liveCursor: string;
  viewCursor: string;
  onScrub: (cursor: string) => void;
  onLive: () => void;
}) {
  const track = useRef<HTMLDivElement>(null);
  const sorted = useMemo(
    () => [...events].sort((a, b) => a.seq - b.seq),
    [events],
  );
  const minSeq = sorted[0]?.seq ?? 0;
  const maxSeq = Math.max(seqOf(liveCursor), sorted.at(-1)?.seq ?? 0, 1);
  const span = Math.max(1, maxSeq - minSeq);
  const viewSeq = seqOf(viewCursor || liveCursor);
  const isLive = !viewCursor || viewCursor === liveCursor;
  const active = sorted.find((e) => e.seq === viewSeq) || sorted.find((e) => e.cursor === viewCursor);

  const xFor = (seq: number) => ((seq - minSeq) / span) * 100;

  const pick = (clientX: number) => {
    const el = track.current;
    if (!el || !sorted.length) return;
    const rect = el.getBoundingClientRect();
    const t = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
    const approx = minSeq + t * span;
    let best = sorted[0];
    let bestDist = Infinity;
    for (const ev of sorted) {
      const d = Math.abs(ev.seq - approx);
      if (d < bestDist) {
        best = ev;
        bestDist = d;
      }
    }
    onScrub(best.cursor);
  };

  const majors = useMemo(() => {
    const ticks: { seq: number; label: string }[] = [];
    const step = Math.max(1, Math.ceil(span / 8));
    for (let s = minSeq; s <= maxSeq; s += step) {
      const ev = sorted.find((e) => e.seq === s) || sorted.find((e) => e.seq >= s);
      ticks.push({
        seq: s,
        label: ev ? shortTime(ev.recorded_at_ms) : `main@${s}`,
      });
    }
    return ticks;
  }, [minSeq, maxSeq, span, sorted]);

  return (
    <div className="ruler" aria-label="History ruler">
      <div className="ruler-meta">
        <span className="k">Cursor</span>
        <span className="v mono" title={eventSummary(active, viewCursor || liveCursor)}>
          {eventSummary(active, viewCursor || liveCursor || "main@0")}
        </span>
      </div>
      <div
        className="ruler-track"
        ref={track}
        onPointerDown={(e) => {
          (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
          pick(e.clientX);
        }}
        onPointerMove={(e) => {
          if (e.buttons !== 1) return;
          pick(e.clientX);
        }}
      >
        <div className="ruler-band">
          {sorted.map((ev) => (
            <div
              key={ev.seq}
              className={`ruler-event${ev.kind.includes("fail") ? " fail" : ""}`}
              style={{ left: `${xFor(ev.seq)}%` }}
              title={`${ev.cursor} · ${ev.message}`}
            />
          ))}
          <div
            className="ruler-playhead"
            style={{ left: `${xFor(viewSeq)}%` }}
          />
        </div>
        <div className="ruler-labels">
          {majors.map((t) => (
            <div
              key={t.seq}
              className="ruler-label mono"
              style={{ left: `${xFor(t.seq)}%` }}
            >
              {t.label}
            </div>
          ))}
        </div>
      </div>
      <div className="ruler-live">
        <button type="button" disabled={isLive} onClick={onLive}>
          Live head
        </button>
      </div>
    </div>
  );
}
