import { useEffect, useRef, useState } from "react";
import type { ProjectSummary } from "../api/types";

export function Brand() {
  return (
    <strong className="brand">
      <svg width="22" height="19" viewBox="0 0 23 20" fill="currentColor" aria-hidden>
        <path d="M0 19 10 1h4L4 19zm8 0 7.8-14L23 19h-4.7l-2.6-5.5-3 5.5Z" />
      </svg>
      AUTO
    </strong>
  );
}

export function ProjectSwitcher({
  projects,
  currentId,
  onSelect,
  onCreate,
}: {
  projects: ProjectSummary[];
  currentId: string;
  onSelect: (id: string) => void;
  onCreate: (example: "" | "river-levels") => void;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const current = projects.find((p) => p.id === currentId);

  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("keydown", key);
    };
  }, [open]);

  return (
    <div className="project-switch" ref={root}>
      <button type="button" onClick={() => setOpen((v) => !v)} aria-expanded={open}>
        <span>{current?.name || "Projects"}</span>
        {current && <span className="muted">{current.slug}</span>}
      </button>
      {open && (
        <div className="project-menu" role="menu">
          {projects.map((p) => (
            <button
              key={p.id}
              type="button"
              className={`row${p.id === currentId ? " is-active" : ""}`}
              onClick={() => {
                onSelect(p.id);
                setOpen(false);
              }}
            >
              <span>{p.name}</span>
              <span className="slug">{p.slug}</span>
            </button>
          ))}
          <div className="actions">
            <button
              type="button"
              onClick={() => {
                onCreate("river-levels");
                setOpen(false);
              }}
            >
              New river-levels
            </button>
            <button
              type="button"
              onClick={() => {
                onCreate("");
                setOpen(false);
              }}
            >
              New blank project
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
