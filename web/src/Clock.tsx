import { useEffect, useRef, useState } from "react";
import {
  History,
  ChevronLeft,
  ChevronRight,
  Minus,
  Plus,
  CornerUpLeft,
  CalendarDays,
} from "lucide-react";
const day = 86400_000;
const spans = [
  5, 15, 30, 60, 180, 360, 720, 1440, 4320, 10080, 20160, 40320, 80640,
].map((n) => n * 60_000);
export function fitRecent(now: number, start: number, events: any[]) {
  const times = [
    ...new Set<number>(
      events
        .filter((e) => !/(presence|heartbeat|progress|typing)/i.test(e.kind))
        .map((e) => e.recorded_at_ms),
    ),
  ].sort((a, b) => b - a);
  const need =
    now - (times.length < 2 ? start : times[Math.min(7, times.length - 1)]);
  let span = spans.find((x) => x >= need) || spans[spans.length - 1];
  while (span < need) span *= 2;
  return span;
}
export function projectZone(graph?: any): string {
  return graph?.zone || "UTC";
}
function zoneParts(ms: number, zone?: string) {
  const tz = zone || "UTC";
  const parts = new Intl.DateTimeFormat("en-GB", {
    timeZone: tz,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  }).formatToParts(new Date(ms));
  const get = (t: string) => parts.find((p) => p.type === t)?.value || "00";
  const h = get("hour") === "24" ? "00" : get("hour");
  return {
    year: get("year"),
    month: get("month"),
    day: get("day"),
    hour: h,
    minute: get("minute"),
    second: get("second"),
  };
}
export function zoneTag(ms: number, zone?: string): string {
  const tz = zone || "UTC";
  if (tz === "UTC" || tz === "Etc/UTC") return "UTC";
  try {
    const parts = new Intl.DateTimeFormat("en-US", {
      timeZone: tz,
      timeZoneName: "short",
    }).formatToParts(new Date(ms));
    return parts.find((p) => p.type === "timeZoneName")?.value || tz;
  } catch {
    return tz;
  }
}
export function sameCalendarDay(
  ms: number,
  zoneA?: string,
  zoneB?: string,
): boolean {
  const a = zoneParts(ms, zoneA || "UTC");
  const b = zoneParts(
    ms,
    zoneB || Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC",
  );
  return a.year === b.year && a.month === b.month && a.day === b.day;
}
export function formatProjectTime(
  ms: number,
  zone?: string,
  opts?: {
    span?: number;
    includeDate?: boolean;
    includeZone?: boolean;
    seconds?: boolean;
    browserZone?: string;
  },
): string {
  const tz = zone || "UTC";
  const span = opts?.span ?? 1;
  const crossesDay = !sameCalendarDay(ms, tz, opts?.browserZone);
  const showDate = opts?.includeDate || span >= day || crossesDay;
  const showTime = span <= day || opts?.seconds;
  const showSeconds = opts?.seconds ?? span < 3600000;
  const text = new Date(ms).toLocaleString("en-GB", {
    timeZone: tz,
    ...(showDate ? { day: "numeric", month: "short" as const } : {}),
    ...(showTime
      ? {
          hour: "2-digit",
          minute: "2-digit",
          second: showSeconds ? "2-digit" : undefined,
          hour12: false,
        }
      : {}),
  });
  return opts?.includeZone === false ? text : `${text} ${zoneTag(ms, tz)}`;
}
export function toZoneDateTimeInput(ms: number, zone?: string): string {
  const p = zoneParts(ms, zone || "UTC");
  const sub = String(((ms % 1000) + 1000) % 1000).padStart(3, "0");
  return `${p.year}-${p.month}-${p.day}T${p.hour}:${p.minute}:${p.second}.${sub}`;
}
export function fromZoneDateTimeInput(raw: string, zone?: string): number {
  const m = raw
    .trim()
    .match(
      /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::(\d{2})(?:\.(\d{1,3}))?)?$/,
    );
  if (!m) return NaN;
  const [, yy, mo, dd, hh, mi, ss = "00", ms = "0"] = m;
  const sub = Number(ms.padEnd(3, "0"));
  const tz = zone || "UTC";
  const targetUtc = Date.UTC(
    Number(yy),
    Number(mo) - 1,
    Number(dd),
    Number(hh),
    Number(mi),
    Number(ss),
    sub,
  );
  if (tz === "UTC" || tz === "Etc/UTC") return targetUtc;
  // Iterative offset resolution for IANA zones (handles DST cleanly).
  let guess = targetUtc;
  for (let i = 0; i < 3; i++) {
    const p = zoneParts(guess, tz);
    const asUtc = Date.UTC(
      Number(p.year),
      Number(p.month) - 1,
      Number(p.day),
      Number(p.hour),
      Number(p.minute),
      Number(p.second),
      sub,
    );
    const diff = targetUtc - asUtc;
    if (diff === 0) break;
    guess += diff;
  }
  return guess;
}
const when = (n: number, span: number, zone?: string) =>
  formatProjectTime(n, zone, { span, includeZone: false });
function eventLabel(e: any): string {
  return (e.message || e.kind || "Project changed")
    .replace(/[._]/g, " ")
    .replace(/\bmain\b/g, "current version");
}
export function ClockBar({
  graph,
  timeline,
  at,
  go,
  view,
  actor,
  open,
  earlier,
}: any) {
  const track = useRef<HTMLDivElement>(null),
    inner = useRef<any>(null),
    timer = useRef(0),
    touches = useRef(new Map<number, number>());
  const [cursor, set] = useState<number | null>(null),
    [scale, zoom] = useState(0),
    [date, calendar] = useState(false),
    [dotInfo, setDotInfo] = useState<any>(null);
  const zone = projectZone(graph);
  const key = ["clock", actor, graph.project.id, view].join("/");
  const events = timeline?.history || [],
    now = timeline?.now_ms || Date.now(),
    first = timeline?.created_at_ms || events.at(-1)?.recorded_at_ms || now;
  const t = at ? graph.time_ms || graph.recorded_at_ms || now : now,
    span = scale || fitRecent(now, first, events);
  const end = Math.min(
      now,
      Math.max(Math.min(now, first + span), t + span / 2),
    ),
    start = end - span;
  const active = cursor ?? t;
  const limit = (x: number) => Math.max(first, Math.min(now, Math.round(x)));
  const pos = (x: number) => (100 * (x - start)) / span;
  const loc = (clientX: number) => {
    const el = track.current!.getBoundingClientRect();
    return limit(start + ((clientX - el.left) / el.width) * span);
  };
  const scaleTo = (s: number) => {
    let n = s ? Math.min(day * 365 * 500, Math.max(1000, Math.round(s))) : 0;
    zoom(n);
    localStorage.setItem(key, String(n));
  };
  const settle = (n: number) => {
    set(null);
    if (n != null && Number.isFinite(n)) go(new Date(limit(n)).toISOString());
  };
  const step = (dir: number) => {
    const i = at ? events.findIndex((e: any) => e.cursor === graph.cursor) : -1;
    if (i === -1 && at && dir === 1) return go("");
    const item =
      i < 0 && at
        ? events.find((e: any) => e.recorded_at_ms < t)
        : events[i - dir];
    if (item) go(item.cursor);
    else if (dir > 0) go("");
    else earlier();
  };
  const groups: { left: number; events: any[] }[] = [];
  for (const e of [...events].reverse()) {
    let left = pos(e.recorded_at_ms);
    if (left < 0 || left > 100) continue;
    const last = groups.at(-1);
    if (last && left - last.left < 1.2) last.events.push(e);
    else groups.push({ left, events: [e] });
  }
  useEffect(() => {
    zoom(Number(localStorage.getItem(key)) || 0);
    set(null);
    calendar(false);
  }, [key]);
  const cancel = () => {
    window.clearTimeout(timer.current);
    touches.current.clear();
    inner.current = null;
    set(null);
  };
  useEffect(() => {
    const el = track.current;
    if (!el) return;
    function wheel(e: WheelEvent) {
      if (!el || touches.current.size || (!e.deltaX && !e.deltaY)) return;
      if (e.cancelable) e.preventDefault();
      e.stopPropagation();
      const d = e.deltaMode ? 20 : 1;
      if (e.ctrlKey || e.metaKey) {
        scaleTo(span * Math.exp(Math.max(-1, Math.min(1, e.deltaY * 0.01))));
        return;
      }
      if (!inner.current) inner.current = { value: t, span };
      const g = inner.current;
      g.value = limit(
        g.value + (((e.deltaX || e.deltaY) * d) / el.clientWidth) * g.span,
      );
      set(g.value);
      clearTimeout(timer.current);
      timer.current = window.setTimeout(() => {
        inner.current = null;
        settle(g.value);
      }, 165);
    }
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  });
  useEffect(() => {
    window.addEventListener("blur", cancel);
    return () => {
      window.removeEventListener("blur", cancel);
      clearTimeout(timer.current);
    };
  }, []);
  // Keep wheel momentum with its first surface when the pointer moves.
  useEffect(() => {
    let owner: Element | null = null,
      last = 0,
      redirect = false;
    const reset = () => {
      owner = null;
      last = 0;
      cancel();
    };
    const handle = (e: WheelEvent) => {
      if (redirect || !(e.target instanceof Element)) return;
      const hit = e.target.closest(".clockbar")
        ? track.current
        : e.target.closest(".workroom canvas");
      const now = performance.now();
      if (!owner?.isConnected || now - last > 160) owner = hit;
      last = now;
      if (!owner || owner.contains(e.target)) return;
      if (e.cancelable) e.preventDefault();
      e.stopPropagation();
      redirect = true;
      try {
        owner.dispatchEvent(
          new WheelEvent("wheel", {
            deltaMode: e.deltaMode,
            deltaX: e.deltaX,
            deltaY: e.deltaY,
            clientX: e.clientX,
            clientY: e.clientY,
            shiftKey: e.shiftKey,
            metaKey: e.metaKey,
            ctrlKey: e.ctrlKey,
            cancelable: true,
          }),
        );
      } finally {
        redirect = false;
      }
    };
    const esc = (e: KeyboardEvent) => {
      if (e.key === "Escape") reset();
    };
    window.addEventListener("wheel", handle, { capture: true, passive: false });
    window.addEventListener("keydown", esc, true);
    window.addEventListener("blur", reset);
    window.addEventListener("popstate", reset);
    return () => {
      window.removeEventListener("wheel", handle, true);
      window.removeEventListener("keydown", esc, true);
      window.removeEventListener("blur", reset);
      window.removeEventListener("popstate", reset);
      clearTimeout(timer.current);
      inner.current = null;
    };
  }, [key]);
  const isDraft = !!at && graph.branch !== "main" && at === graph.branch;
  const isPast = !!at && !isDraft;
  const status = isDraft ? "Draft" : isPast ? "Looking back" : "";
  return (
    <section
      className={"clockbar" + (cursor != null ? " scrubbing" : "")}
      aria-label="Project time"
    >
      {date && (
        <form
          className="picktime"
          onSubmit={(e) => {
            e.preventDefault();
            const n = fromZoneDateTimeInput(
              String(new FormData(e.currentTarget).get("time")),
              zone,
            );
            if (Number.isFinite(n)) {
              calendar(false);
              settle(n);
            }
          }}
        >
          <label>
            Project time ({zoneTag(t, zone)})
            <input
              name="time"
              type="datetime-local"
              step=".001"
              defaultValue={toZoneDateTimeInput(t, zone)}
              required
            />
          </label>
          <button>Go</button>
        </form>
      )}
      {dotInfo && (
        <div className="dot-tip" role="status">
          <span>
            {dotInfo.events.length === 1
              ? eventLabel(dotInfo.events[0])
              : `${dotInfo.events.length} changes · ${eventLabel(dotInfo.events[0])}`}
          </span>
          <small>
            {formatProjectTime(dotInfo.events[0].recorded_at_ms, zone, {
              seconds: true,
            })}
          </small>
        </div>
      )}
      <div className="clockmore">
        <button onClick={() => calendar(!date)} title="Go to a date">
          <CalendarDays size={14} />
        </button>
        <span>{when(start, span, zone)}</span>
        <button onClick={() => scaleTo(span * 2)} title="Show more time">
          <Minus size={13} />
        </button>
        <button onClick={() => scaleTo(0)}>Fit recent</button>
        <button title="Show less time" onClick={() => scaleTo(span / 2)}>
          <Plus size={13} />
        </button>
        <span>{when(end, span, zone)}</span>
      </div>
      <div className="clockline">
        <button title="History" onClick={open}>
          <History size={16} />
          {status || "History"}
        </button>
        <button title="Previous change" onClick={() => step(-1)}>
          <ChevronLeft size={14} />
        </button>
        <div
          className="scale"
          role="slider"
          aria-label="Time"
          aria-valuemin={first}
          aria-valuemax={now}
          aria-valuenow={active}
          aria-valuetext={new Date(active).toLocaleString()}
          tabIndex={0}
          ref={track}
          style={{
            maskImage:
              first < start
                ? "linear-gradient(90deg, transparent, #000 16px, #000 calc(100% - 16px)," +
                  (end < now ? " transparent" : "#000") +
                  ")"
                : end < now
                  ? "linear-gradient(90deg,#000 calc(100% - 16px),transparent)"
                  : "none",
          }}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "ArrowLeft") step(-1);
            if (e.key === "ArrowRight") step(1);
            if (e.key === "End") go("");
            if (e.key === "Home") settle(first);
            if (e.key === "Escape") cancel();
          }}
          onPointerDown={(e) => {
            clearTimeout(timer.current);
            e.stopPropagation();
            e.currentTarget.setPointerCapture(e.pointerId);
            const m = touches.current;
            m.set(e.pointerId, e.clientX);
            if (m.size === 1) {
              inner.current = { value: loc(e.clientX) };
              set(inner.current.value);
            } else {
              const [x, y] = [...m.values()];
              inner.current = { distance: Math.abs(y - x), span };
              set(null);
            }
          }}
          onPointerMove={(e) => {
            const m = touches.current;
            if (!m.has(e.pointerId)) return;
            e.stopPropagation();
            m.set(e.pointerId, e.clientX);
            const g = inner.current;
            if (g?.distance) {
              if (m.size === 2) {
                const [x, y] = [...m.values()];
                scaleTo((g.span * g.distance) / Math.max(2, Math.abs(y - x)));
              }
              return;
            }
            if (g) {
              g.value = loc(e.clientX);
              set(g.value);
            }
          }}
          onPointerUp={(e) => {
            e.stopPropagation();
            if (!touches.current.delete(e.pointerId)) return;
            const g = inner.current;
            if (!touches.current.size) {
              inner.current = null;
              if (g?.value != null) settle(g.value);
            }
          }}
          onPointerCancel={cancel}
          onLostPointerCapture={(e) => {
            if (touches.current.has(e.pointerId)) cancel();
          }}
        >
          {Array.from({ length: 61 }, (_, i) => (
            <i
              key={i}
              style={{
                left: (i / 60) * 100 + "%",
                height: i % 10 === 0 ? 15 : i % 5 === 0 ? 10 : 5,
              }}
            />
          ))}
          {groups.map((g) => {
            const summary =
              (g.events.length === 1
                ? eventLabel(g.events[0])
                : `${g.events.length} changes · ${eventLabel(g.events[0])}`) +
              " · " +
              formatProjectTime(g.events[0].recorded_at_ms, zone, {
                seconds: true,
              });
            return (
              <b
                key={g.left}
                role="button"
                tabIndex={0}
                aria-label={summary}
                style={{ left: g.left + "%" }}
                title={summary}
                onMouseEnter={() => setDotInfo(g)}
                onMouseLeave={() => setDotInfo(null)}
                onFocus={() => setDotInfo(g)}
                onBlur={() => setDotInfo(null)}
                onPointerDown={(e) => {
                  e.stopPropagation();
                  setDotInfo(g);
                }}
                onClick={(e) => {
                  e.stopPropagation();
                  go(g.events[0].cursor);
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    e.stopPropagation();
                    go(g.events[0].cursor);
                  }
                }}
              />
            );
          })}
          <em style={{ left: Math.max(0, Math.min(100, pos(active))) + "%" }} />
        </div>
        <button title="Next change" onClick={() => step(1)}>
          <ChevronRight size={14} />
        </button>
        <button
          onClick={() => calendar(!date)}
          title={formatProjectTime(active, zone, {
            includeDate: true,
            seconds: true,
          })}
        >
          {formatProjectTime(active, zone, { seconds: true })}
        </button>
        {isDraft && (
          <>
            <button className="primary" onClick={open}>
              Review draft
            </button>
            <button
              onClick={() => {
                cancel();
                go("");
              }}
            >
              Now
            </button>
          </>
        )}
        {isPast && (
          <button
            className="returnnow"
            onClick={() => {
              cancel();
              go("");
            }}
          >
            <CornerUpLeft size={13} />
            Back to now
          </button>
        )}
      </div>
    </section>
  );
}
