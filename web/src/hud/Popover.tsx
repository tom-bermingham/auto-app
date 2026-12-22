import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";

/** A small panel that hangs from its own button. Nothing behind it is blocked. */
export function Popover({
  label,
  title,
  className = "",
  panel = "",
  align = "left",
  up = false,
  disabled,
  children,
}: {
  label: ReactNode;
  title?: string;
  className?: string;
  panel?: string;
  align?: "left" | "right";
  up?: boolean;
  disabled?: boolean;
  children: (close: () => void) => ReactNode;
}) {
  const [open, set] = useState(false);
  const root = useRef<HTMLSpanElement>(null);
  const close = () => set(false);
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => {
      if (!root.current?.contains(e.target as Node)) close();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      close();
      root.current?.querySelector("button")?.focus();
    };
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("keydown", key, true);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("keydown", key, true);
    };
  }, [open]);
  return (
    <span className="pop" ref={root}>
      <button
        type="button"
        title={title}
        aria-label={title}
        aria-expanded={open}
        aria-haspopup="dialog"
        className={className + (open ? " active" : "")}
        disabled={disabled}
        onClick={() => set(!open)}
      >
        {label}
      </button>
      {open && (
        <div
          className={`pop-panel ${align} ${up ? "up" : ""} ${panel}`}
          role="dialog"
          aria-label={title}
        >
          {children(close)}
        </div>
      )}
    </span>
  );
}

/** Keeps a panel beside a box while the canvas moves underneath it. */
export function Anchored({
  engine,
  id,
  children,
}: {
  engine: any;
  id: string;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!engine || !el) return;
    const locate = () => {
      const r = engine.space.bounds.get(id);
      if (!r) return;
      const c = engine.camera,
        p = c.screen(r),
        w = el.offsetWidth,
        h = el.offsetHeight,
        side = 222 * c.z;
      let x = p.x + side + 14;
      if (x + w > c.w - 14) x = p.x - w - 14;
      if (x < 14)
        x = Math.max(14, Math.min(p.x + side / 2 - w / 2, c.w - w - 14));
      // Stay clear of the box you type in.
      const y = Math.max(72, Math.min(p.y - 8, c.h - h - 104));
      el.style.left = Math.round(x) + "px";
      el.style.top = Math.round(y) + "px";
    };
    engine.canvas.addEventListener("worldchange", locate);
    const size = new ResizeObserver(locate);
    size.observe(el);
    locate();
    return () => {
      engine.canvas.removeEventListener("worldchange", locate);
      size.disconnect();
    };
  }, [engine, id]);
  return (
    <div className="anchored" ref={ref}>
      {children}
    </div>
  );
}

/** A panel near the last click, such as the one for a connection. */
export function Floating({
  at,
  title,
  close,
  children,
}: {
  at: { x: number; y: number };
  title: string;
  close: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current!;
    const place = () => {
      el.style.left =
        Math.max(14, Math.min(at.x + 12, innerWidth - el.offsetWidth - 14)) +
        "px";
      el.style.top =
        Math.max(72, Math.min(at.y + 12, innerHeight - el.offsetHeight - 22)) +
        "px";
    };
    const size = new ResizeObserver(place);
    size.observe(el);
    place();
    return () => size.disconnect();
  }, [at.x, at.y]);
  useEffect(() => {
    const away = (e: Event) => {
      if (!ref.current?.contains(e.target as Node)) close();
    };
    window.addEventListener("pointerdown", away, true);
    return () => window.removeEventListener("pointerdown", away, true);
  });
  return (
    <div
      className="pop-panel floating"
      ref={ref}
      role="dialog"
      aria-label={title}
    >
      {children}
    </div>
  );
}

/** For actions that cannot be undone: the first press asks, the second acts. */
export function Twice({
  label,
  sure,
  act,
  title,
}: {
  label: ReactNode;
  sure: string;
  act: () => void;
  title?: string;
}) {
  const [asked, ask] = useState(false);
  useEffect(() => {
    if (!asked) return;
    const t = setTimeout(() => ask(false), 4000);
    return () => clearTimeout(t);
  }, [asked]);
  return (
    <button
      type="button"
      title={title}
      className={asked ? "danger" : ""}
      onClick={() => {
        if (asked) act();
        ask(!asked);
      }}
      onBlur={() => ask(false)}
    >
      {asked ? sure : label}
    </button>
  );
}
