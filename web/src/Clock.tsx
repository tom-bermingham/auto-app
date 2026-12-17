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
const when = (n: number, span: number, zone?: string) =>
  new Date(n).toLocaleString("en-GB", {
    timeZone: zone || undefined,
    ...(span >= day ? { day: "numeric", month: "short" as const } : {}),
    ...(span <= day
      ? {
          hour: "2-digit",
          minute: "2-digit",
          second: span < 3600000 ? "2-digit" : undefined,
        }
      : {}),
  });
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
    [date, calendar] = useState(false);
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
  const status =
    at && graph.branch !== "main" && at === graph.branch
      ? "Draft"
      : at
        ? "Looking back"
        : "";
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
            const n = Date.parse(
              String(new FormData(e.currentTarget).get("time")),
            );
            if (Number.isFinite(n)) {
              calendar(false);
              settle(n);
            }
          }}
        >
          <label>
            Local date and time
            <input
              name="time"
              type="datetime-local"
              step=".001"
              defaultValue={new Date(
                t - new Date(t).getTimezoneOffset() * 60000,
              )
                .toISOString()
                .slice(0, 23)}
              required
            />
          </label>
          <button>Go</button>
        </form>
      )}
      <div className="clockmore">
        <button onClick={() => calendar(!date)} title="Go to a date">
          <CalendarDays size={14} />
        </button>
        <span>{when(start, span, graph.zone)}</span>
        <button onClick={() => scaleTo(span * 2)} title="Show more time">
          <Minus size={13} />
        </button>
        <button onClick={() => scaleTo(0)}>Fit recent</button>
        <button title="Show less time" onClick={() => scaleTo(span / 2)}>
          <Plus size={13} />
        </button>
        <span>{when(end, span, graph.zone)}</span>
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
          {groups.map((g) => (
            <b
              key={g.left}
              style={{ left: g.left + "%" }}
              title={
                g.events.length +
                " changes · " +
                when(g.events[0].recorded_at_ms, 1) +
                " – " +
                when(g.events.at(-1).recorded_at_ms, 1)
              }
            />
          ))}
          <em style={{ left: Math.max(0, Math.min(100, pos(active))) + "%" }} />
        </div>
        <button title="Next change" onClick={() => step(1)}>
          <ChevronRight size={14} />
        </button>
        <button
          onClick={() => calendar(!date)}
          title={new Date(active).toLocaleString()}
        >
          {when(active, 1, graph.zone)}
        </button>
        {!!at && (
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
