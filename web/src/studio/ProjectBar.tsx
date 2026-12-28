import { useEffect, useRef, useState } from "react";
import type { ExampleId, ExampleInfo, ProjectSummary } from "../api/types";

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
  examples,
  currentId,
  onSelect,
  onCreate,
}: {
  projects: ProjectSummary[];
  examples: ExampleInfo[];
  currentId: string;
  onSelect: (id: string) => void;
  onCreate: (example: ExampleId) => void;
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
      </button>
      {open && (
        <div className="project-menu" role="menu">
          {projects.length > 0 && (
            <div className="menu-section">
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
                </button>
              ))}
            </div>
          )}
          {examples.length > 0 && (
            <div className="menu-section">
              <p className="menu-label">Living examples</p>
              {examples.map((ex) => (
                <button
                  key={ex.id}
                  type="button"
                  className="row example-row"
                  onClick={() => {
                    onCreate(ex.id as ExampleId);
                    setOpen(false);
                  }}
                >
                  <span className="example-name">{ex.name}</span>
                  <span className="example-tagline">{ex.tagline}</span>
                </button>
              ))}
            </div>
          )}
          <div className="actions">
            <button
              type="button"
              onClick={() => {
                onCreate("");
                setOpen(false);
              }}
            >
              New blank canvas
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
