import { useEffect, useRef, useState } from "react";
import {
  History,
  ChevronLeft,
  ChevronRight,
  Minus,
  Plus,
  CornerUpLeft,
} from "lucide-react";
import { Popover } from "./hud/Popover";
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
export const localZone = () =>
  Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
export function eventLabel(e: any): string {
  if (/^baseline$/i.test(e.message || e.kind)) return "Project created";
  if (/^graph[ ._]edited$/i.test(e.message || e.kind)) return "Project edited";
  return (e.message || e.kind || "Project changed")
    .replace(/[._]/g, " ")
    .replace(/\bmain\b/g, "current version")
    .replace(/^./, (c: string) => c.toUpperCase());
}
export const noise = /(presence|heartbeat|progress|typing)/i;
const sec = 1000,
  min = 60 * sec,
  hour = 60 * min;
const steps = [
  sec, 5 * sec, 10 * sec, 30 * sec, min, 2 * min, 5 * min, 10 * min, 30 * min,
  hour, 2 * hour, 6 * hour, 12 * hour, day, 2 * day, 7 * day, 14 * day,
  28 * day, 91 * day, 364 * day, 1820 * day, 18200 * day,
];
const pick = (span: number, width: number, px: number) =>
  steps.find((s) => (s / span) * width >= px) || steps[steps.length - 1];
const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
// The arc clears the top of the input, then falls away on either side of it.
const TOP = 37,
  BEND = 0.000285,
  TALL = 128;

/**
 * Time as a dial. The playhead stays put and time turns underneath it, so
 * the present, a drag and a jump all look like the same movement.
 */
export function ClockBar({
  graph,
  timeline,
  at,
  go,
  view,
  actor,
  open,
  earlier,
  waiting,
}: any) {
  const track = useRef<HTMLDivElement>(null),
    held = useRef<any>(null),
    fingers = useRef(new Map<number, number>()),
    settleTimer = useRef(0),
    lastPeek = useRef(0),
    skew = useRef(0),
    aim = useRef<number | null>(null),
    middle = useRef(0);
  const [width, resize] = useState(880),
    [scale, zoom] = useState(0),
    [center, draw] = useState(0),
    [grabbed, grab] = useState(false),
    [, beat] = useState(0),
    [tip, point] = useState<any>(null),
    [under, land] = useState<any>(null);
  const zone = localZone();
  const key = ["dial", actor, graph.project.id, view].join("/");
  useEffect(() => {
    if (timeline?.now_ms) skew.current = timeline.now_ms - Date.now();
  }, [timeline?.now_ms]);
  const now = Date.now() + skew.current;
  const events = (timeline?.history || []).filter(
    (e: any) => !noise.test(e.kind),
  );
  const first =
    timeline?.created_at_ms || events.at(-1)?.recorded_at_ms || now;
  // Half of the dial is the future, so show twice the recent past.
  const span = scale || 2 * fitRecent(now, first, events);
  const recorded = graph.time_ms || graph.recorded_at_ms;
  const target = !at
    ? now
    : waiting || !recorded
      ? (aim.current ?? middle.current) || now
      : recorded;
  const place = (n: number) => {
    middle.current = n;
    draw(n);
  };
  const limit = (n: number) => Math.max(first, Math.min(now, n));

  useEffect(() => {
    const el = track.current!;
    const size = new ResizeObserver(() => resize(el.clientWidth || 880));
    size.observe(el);
    return () => size.disconnect();
  }, []);
  useEffect(() => {
    zoom(Number(localStorage.getItem(key)) || 0);
  }, [key]);
  useEffect(() => {
    if (at) return;
    const t = setInterval(() => beat((n) => n + 1), span < hour ? 200 : 1000);
    return () => clearInterval(t);
  }, [at, span < hour]);
  // Glide to wherever time is now meant to be.
  useEffect(() => {
    if (grabbed || held.current) return;
    const far = Math.abs(target - middle.current);
    if (!middle.current || far > span * 3 || still()) return place(target);
    let frame = 0;
    const move = () => {
      const left = target - middle.current;
      if (Math.abs(left) < (span / width) * 0.4) return place(target);
      place(middle.current + left * 0.2);
      frame = requestAnimationFrame(move);
    };
    move();
    return () => cancelAnimationFrame(frame);
  }, [target, grabbed]);

  const scaleTo = (s: number) => {
    const n = s ? Math.min(day * 365 * 100, Math.max(20 * sec, s)) : 0;
    zoom(n);
    localStorage.setItem(key, String(Math.round(n)));
  };
  const near = (t: number, px: number) => {
    let best: any = null,
      gap = (px / width) * span;
    for (const e of events) {
      const d = Math.abs(e.recorded_at_ms - t);
      if (d < gap) {
        gap = d;
        best = e;
      }
    }
    return best;
  };
  /** Events and the present pull the playhead in when it passes close by. */
  const pull = (t: number) => {
    const live = now - t < (12 / width) * span;
    const e = live ? null : near(t, 7);
    return { t: live ? now : e ? e.recorded_at_ms : t, e, live };
  };
  const visit = (r: { t: number; e: any; live: boolean }) => {
    aim.current = r.t;
    if (r.live) {
      if (at) go("");
    } else go(r.e ? r.e.cursor : new Date(Math.round(r.t)).toISOString());
  };
  const turn = (raw: number) => {
    const r = pull(limit(raw));
    if (held.current) held.current.at = r;
    place(r.t);
    point(null);
    land(r.e);
    // Let the canvas follow the hand, without asking for every pixel.
    if (!r.live && performance.now() - lastPeek.current > 260) {
      lastPeek.current = performance.now();
      visit(r);
    }
  };
  const release = () => {
    const g = held.current;
    held.current = null;
    grab(false);
    point(null);
    if (g?.at) visit(g.at);
  };
  const cancel = () => {
    clearTimeout(settleTimer.current);
    fingers.current.clear();
    const g = held.current;
    held.current = null;
    grab(false);
    point(null);
    if (g?.at) go(g.home);
  };
  const step = (dir: number) => {
    const here = at ? recorded || middle.current : Infinity;
    const i = at ? events.findIndex((e: any) => e.cursor === graph.cursor) : -1;
    const next =
      i >= 0
        ? events[i - dir]
        : dir < 0
          ? events.find((e: any) => e.recorded_at_ms < here)
          : [...events].reverse().find((e: any) => e.recorded_at_ms > here);
    if (next) visit({ t: next.recorded_at_ms, e: next, live: false });
    else if (dir > 0) at && go("");
    else earlier();
  };

  useEffect(() => {
    const el = track.current!;
    const wheel = (e: WheelEvent) => {
      if (fingers.current.size || (!e.deltaX && !e.deltaY)) return;
      if (e.cancelable) e.preventDefault();
      e.stopPropagation();
      if (e.ctrlKey || e.metaKey)
        return scaleTo(
          span * Math.exp(Math.max(-1, Math.min(1, e.deltaY * 0.01))),
        );
      held.current ||= { home: at, free: middle.current };
      grab(true);
      const g = held.current;
      g.free = limit(
        g.free +
          (((e.deltaX || e.deltaY) * (e.deltaMode ? 20 : 1)) / width) * span,
      );
      turn(g.free);
      clearTimeout(settleTimer.current);
      settleTimer.current = window.setTimeout(release, 170);
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  });
  const abandon = useRef(cancel);
  abandon.current = cancel;
  // Keep wheel momentum with the surface it started on.
  useEffect(() => {
    let owner: Element | null = null,
      last = 0,
      redirect = false;
    const handle = (e: WheelEvent) => {
      if (redirect || !(e.target instanceof Element)) return;
      const hit = e.target.closest(".clockbar")
        ? track.current
        : e.target.closest(".workroom canvas");
      const t = performance.now();
      if (!owner?.isConnected || t - last > 160) owner = hit;
      last = t;
      if (!owner || owner.contains(e.target)) return;
      if (e.cancelable) e.preventDefault();
      e.stopPropagation();
      redirect = true;
      owner.dispatchEvent(new WheelEvent("wheel", e));
      redirect = false;
    };
    const drop = () => {
      owner = null;
      if (held.current) abandon.current();
    };
    const esc = (e: KeyboardEvent) => {
      if (e.key === "Escape") drop();
    };
    window.addEventListener("wheel", handle, { capture: true, passive: false });
    window.addEventListener("keydown", esc, true);
    window.addEventListener("blur", drop);
    return () => {
      window.removeEventListener("wheel", handle, true);
      window.removeEventListener("keydown", esc, true);
      window.removeEventListener("blur", drop);
      clearTimeout(settleTimer.current);
    };
  }, []);

  // --- drawing
  const half = width / 2;
  const curve = (dx: number) => TOP + BEND * dx * dx;
  const xOf = (t: number) => ((t - center) / span) * width;
  const minor = pick(span, width, 8.5),
    major = pick(span, width, 104);
  const shift = -new Date(center || now).getTimezoneOffset() * min;
  const from = center - span / 2,
    to = center + span / 2;
  let past = "",
    future = "";
  const labels: { x: number; t: number }[] = [];
  for (
    let t = Math.ceil((from + shift) / minor) * minor - shift;
    t <= to;
    t += minor
  ) {
    const x = xOf(t),
      y = curve(x),
      lean = 2 * BEND * x,
      n = Math.hypot(1, lean),
      big = Math.round(t + shift) % major === 0,
      size = (big ? 7.5 : 4.5) + 5 * Math.exp(-((x / 34) ** 2)),
      ux = (lean / n) * size,
      uy = size / n;
    const mark = `M${(half + x + ux).toFixed(1)} ${(y - uy).toFixed(1)}L${(half + x - ux).toFixed(1)} ${(y + uy).toFixed(1)}`;
    if (t > now) future += mark;
    else past += mark;
    if (big) labels.push({ x, t });
  }
  const dots: { x: number; n: number; e: any }[] = [];
  for (const e of events) {
    const x = xOf(e.recorded_at_ms);
    if (Math.abs(x) > half) continue;
    const prev = dots.at(-1);
    if (prev && Math.abs(prev.x - x) < 9) prev.n++;
    else dots.push({ x, n: 1, e });
  }
  const stamp = (t: number) => {
    const d = new Date(t);
    const midnight = !d.getHours() && !d.getMinutes() && !d.getSeconds();
    return major >= day || midnight
      ? d.toLocaleDateString([], { day: "numeric", month: "short" })
      : d.toLocaleTimeString([], {
          hour: "numeric",
          minute: "2-digit",
          second: major < min ? "2-digit" : undefined,
        });
  };
  const full = (t: number) =>
    formatProjectTime(t, zone, {
      seconds: true,
      includeZone: false,
      browserZone: zone,
    });

  const isDraft = !!at && graph.branch !== "main" && at === graph.branch;
  const moving = grabbed && !held.current?.at?.live;
  const isPast = (!!at && !isDraft) || moving;
  const tipX = tip ? Math.max(-half + 110, Math.min(half - 110, tip.x)) : 0;
  return (
    <section
      className={
        "clockbar" + (grabbed ? " scrubbing" : "") + (isPast ? " past" : "")
      }
      aria-label="Project time"
    >
      <div className="when">
        <button title="Previous change" onClick={() => step(-1)}>
          <ChevronLeft size={15} />
        </button>
        <Popover
          up
          title="History"
          className="when-now"
          panel="when-panel"
          label={
            isDraft ? (
              "Draft"
            ) : isPast ? (
              <>
                {full(center)}
                {grabbed && under && <small>{eventLabel(under)}</small>}
              </>
            ) : (
              <>
                <i className="pulse" />
                Now
              </>
            )
          }
        >
          {(close) => (
            <>
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  const n = fromZoneDateTimeInput(
                    String(new FormData(e.currentTarget).get("time")),
                    zone,
                  );
                  if (!Number.isFinite(n)) return;
                  close();
                  visit(pull(limit(n)));
                }}
              >
                <label>
                  Go to
                  <input
                    name="time"
                    type="datetime-local"
                    step="1"
                    defaultValue={toZoneDateTimeInput(center || now, zone).slice(
                      0,
                      19,
                    )}
                    required
                  />
                </label>
                <button>Go</button>
              </form>
              <div className="zooms">
                <span>Zoom</span>
                <button title="Show more time" onClick={() => scaleTo(span * 2)}>
                  <Minus size={14} />
                </button>
                <button title="Show less time" onClick={() => scaleTo(span / 2)}>
                  <Plus size={14} />
                </button>
                <button onClick={() => scaleTo(0)}>Fit</button>
              </div>
              <button
                className="row"
                onClick={() => {
                  close();
                  open();
                }}
              >
                <History size={15} />
                All history
              </button>
            </>
          )}
        </Popover>
        <button title="Next change" disabled={!at} onClick={() => step(1)}>
          <ChevronRight size={15} />
        </button>
        {isDraft && <button onClick={open}>Review draft</button>}
        {(isDraft || (!!at && !grabbed)) && (
          <button className="returnnow" onClick={() => go("")}>
            <CornerUpLeft size={13} />
            Back to now
          </button>
        )}
      </div>
      <div
        className="scale"
        role="slider"
        aria-label="Time"
        aria-valuemin={first}
        aria-valuemax={now}
        aria-valuenow={Math.round(center)}
        aria-valuetext={at ? full(center) : "Now"}
        tabIndex={0}
        ref={track}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "ArrowLeft") step(-1);
          if (e.key === "ArrowRight") step(1);
          if (e.key === "End") go("");
          if (e.key === "Home") visit({ t: first, e: null, live: false });
        }}
        onPointerDown={(e) => {
          e.stopPropagation();
          e.currentTarget.setPointerCapture(e.pointerId);
          clearTimeout(settleTimer.current);
          fingers.current.set(e.pointerId, e.clientX);
          if (fingers.current.size === 1)
            held.current = { home: at, x: e.clientX, start: middle.current };
          else {
            const [a, b] = [...fingers.current.values()];
            held.current = { home: at, gap: Math.abs(a - b), span };
          }
        }}
        onPointerMove={(e) => {
          const g = held.current,
            r = e.currentTarget.getBoundingClientRect();
          if (!fingers.current.has(e.pointerId)) {
            const x = e.clientX - r.left - half;
            const hit = near(center + (x / width) * span, 9);
            point(hit ? { e: hit, x: xOf(hit.recorded_at_ms) } : null);
            return;
          }
          fingers.current.set(e.pointerId, e.clientX);
          if (!g) return;
          if (g.gap) {
            const [a, b] = [...fingers.current.values()];
            if (fingers.current.size === 2)
              scaleTo((g.span * g.gap) / Math.max(8, Math.abs(a - b)));
            return;
          }
          const dx = e.clientX - g.x;
          if (!g.moved && Math.abs(dx) < 4) return;
          g.moved = true;
          grab(true);
          turn(g.start - (dx / width) * span);
        }}
        onPointerUp={(e) => {
          if (!fingers.current.delete(e.pointerId) || fingers.current.size)
            return;
          const g = held.current;
          if (g?.moved) return release();
          held.current = null;
          if (!g || g.gap) return;
          const r = e.currentTarget.getBoundingClientRect();
          const t = center + ((e.clientX - r.left - half) / width) * span;
          visit(pull(limit(t)));
        }}
        onPointerCancel={cancel}
        onPointerLeave={() => !held.current && point(null)}
      >
        <svg width={width} height={TALL} aria-hidden="true">
          <path className="ticks" d={past} />
          <path className="ticks ahead" d={future} />
          {labels.map((l) => (
            <text
              key={l.t}
              x={half + l.x}
              y={curve(l.x) - 17}
              opacity={
                (l.t > now ? 0.45 : 1) *
                Math.min(1, Math.max(0, (Math.abs(l.x) - 26) / 30))
              }
            >
              {stamp(l.t)}
            </text>
          ))}
          {dots.map((d) => (
            <circle
              key={d.e.cursor}
              className={
                "event" +
                (/fail|error/i.test(d.e.kind + d.e.message)
                  ? " bad"
                  : /run|exec|publi|generat/i.test(d.e.kind)
                    ? " ran"
                    : "") +
                (tip?.e === d.e ? " hot" : "")
              }
              cx={half + d.x}
              cy={curve(d.x)}
              r={d.n > 1 ? 5 : 4}
            />
          ))}
          <path className="playhead" d={`M${half} ${TOP - 17}V${TOP + 15}`} />
        </svg>
        {tip && (
          <div className="dot-tip" style={{
              left: half + tipX,
              // Near the middle, rise above the time instead of covering it.
              top: Math.abs(tip.x) < 190 ? -72 : curve(tip.x) - 54,
            }}
            role="status"
          >
            <span>{eventLabel(tip.e)}</span>
            <small>{full(tip.e.recorded_at_ms)}</small>
          </div>
        )}
      </div>
    </section>
  );
}
