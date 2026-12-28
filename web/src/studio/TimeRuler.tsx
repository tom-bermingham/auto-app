import { useMemo, useRef, useState } from "react";
import type { HistoryEvent } from "../api/types";
import { quietTime } from "./display";

function seqOf(cursor: string): number {
  const m = /^main@(\d+)$/.exec(cursor);
  return m ? Number(m[1]) : 0;
}

function humanEventNote(ev: HistoryEvent | undefined): string {
  if (!ev) return "Earlier";
  let msg = (ev.message || "").replace(/\s+/g, " ").trim();
  if (!msg) {
    msg = (ev.kind || "").replace(/[._]/g, " ").replace(/\s+/g, " ").trim();
  }
  if (/non-numeric|offline/i.test(msg)) {
    msg = "Convert failed";
  } else if (ev.kind === "box.failed") {
    msg = "Convert failed";
  } else if (/^Ran\s+/i.test(msg)) {
    const target = msg.replace(/^Ran\s+/i, "").trim();
    if (/river\s*feed/i.test(target)) msg = "River feed updated";
    else if (/gauge/i.test(target)) msg = "Gauge readings updated";
    else if (/convert/i.test(target)) msg = "Convert updated";
    else msg = `${target} updated`;
  } else if (/publish|river feed/i.test(msg)) {
    msg = "River feed updated";
  }
  return msg || "Earlier";
}

function liveNote(events: HistoryEvent[]): string {
  const last = [...events].sort((a, b) => a.seq - b.seq).at(-1);
  if (!last) return "Live";
  const note = humanEventNote(last);
  if (/failed|offline|needs/i.test(note)) return "Live";
  if (note === "Earlier") return "Live";
  return note;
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
  const [hoverSeq, setHoverSeq] = useState<number | null>(null);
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

  const ticks = useMemo(() => {
    const out: { seq: number; major: boolean }[] = [];
    const step = Math.max(1, Math.ceil(span / 24));
    const majorEvery = Math.max(1, Math.ceil(span / 8));
    for (let s = minSeq; s <= maxSeq; s += step) {
      out.push({ seq: s, major: (s - minSeq) % majorEvery === 0 || s === maxSeq });
    }
    return out;
  }, [minSeq, maxSeq, span]);

  const labelSeq = hoverSeq ?? (isLive ? null : viewSeq);
  const labelEv =
    labelSeq == null
      ? null
      : sorted.find((e) => e.seq === labelSeq) ||
        sorted.reduce<HistoryEvent | null>((best, ev) => {
          if (!best) return ev;
          return Math.abs(ev.seq - labelSeq) < Math.abs(best.seq - labelSeq) ? ev : best;
        }, null);

  const metaText = isLive
    ? liveNote(sorted)
    : `Earlier · ${humanEventNote(active)}`;

  return (
    <div className="ruler" aria-label="History">
      <div className={`ruler-meta${isLive ? "" : " is-hist"}`}>
        <span className="live-dot" aria-hidden />
        <span className="v" title={metaText}>
          {isLive && metaText === "Live" ? "Live" : metaText}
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
          const el = track.current;
          if (!el || !sorted.length) return;
          const rect = el.getBoundingClientRect();
          const t = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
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
          setHoverSeq(best.seq);
          if (e.buttons === 1) pick(e.clientX);
        }}
        onPointerLeave={() => setHoverSeq(null)}
      >
        <div className="ruler-band">
          {ticks.map((t) => (
            <div
              key={`t-${t.seq}`}
              className={`ruler-tick${t.major ? " major" : ""}`}
              style={{ left: `${xFor(t.seq)}%` }}
            />
          ))}
          {sorted.map((ev) => (
            <div
              key={ev.seq}
              className={`ruler-event${ev.kind.includes("fail") ? " fail" : ""}`}
              style={{ left: `${xFor(ev.seq)}%` }}
              title={humanEventNote(ev)}
            />
          ))}
          <div
            className="ruler-playhead"
            style={{ left: `${xFor(viewSeq)}%` }}
          />
          {labelEv && labelSeq != null && (
            <div
              className="ruler-active-label"
              style={{ left: `${xFor(labelSeq)}%`, top: 22 }}
            >
              {quietTime(labelEv.recorded_at_ms) || humanEventNote(labelEv)}
            </div>
          )}
        </div>
      </div>
      <div className="ruler-live">
        <button type="button" disabled={isLive} onClick={onLive}>
          {isLive ? "Now" : "Return to live"}
        </button>
      </div>
    </div>
  );
}
