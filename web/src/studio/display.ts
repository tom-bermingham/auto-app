import type { BoxNode, Publication } from "../api/types";

export const NODE_W = 228;
export const NODE_H = 104;

export function appLabel(appId: string): string {
  switch (appId) {
    case "asset_table":
      return "Table";
    case "fetch_data":
      return "Fetch";
    case "transform_data":
      return "Transform";
    case "publish_files":
      return "Publish";
    default:
      return appId;
  }
}

export function execTone(status: string): "idle" | "ok" | "fail" | "run" {
  const s = status.toLowerCase();
  if (s === "failed" || s === "error") return "fail";
  if (s === "succeeded" || s === "ok") return "ok";
  if (s === "running" || s === "queued") return "run";
  return "idle";
}

/** Quiet human note only when something needs attention. Healthy = no label. */
export function attentionNote(box: BoxNode): string | null {
  const tone = execTone(box.execution?.status || "");
  if (tone !== "fail") return null;
  const err = (box.execution?.error || "").toLowerCase();
  if (/offline/.test(err)) return "Offline";
  return "Needs attention";
}

type Reading = { label: string; value: string };

function fmtMetres(n: number): string {
  return `${n.toFixed(2)} m`;
}

function rowReading(
  rows: unknown,
  opts: { rowKey: string; rowId: string; field: string; label: string },
): Reading | null {
  if (!Array.isArray(rows)) return null;
  for (const row of rows) {
    if (!row || typeof row !== "object") continue;
    const r = row as Record<string, unknown>;
    if (String(r[opts.rowKey] ?? "") !== opts.rowId) continue;
    const raw = r[opts.field];
    if (typeof raw === "number") {
      return {
        label: opts.label,
        value:
          opts.field === "m" || opts.field === "cm"
            ? fmtMetres(opts.field === "cm" ? raw / 100 : raw)
            : String(raw),
      };
    }
    if (typeof raw === "string") {
      return { label: opts.label, value: raw };
    }
  }
  return null;
}

/** Prefer config.display, then common river-levels shapes. */
export function primaryReading(box: BoxNode, pubs: Publication[]): Reading | null {
  const display = (box.config?.display ?? null) as
    | { row_key?: string; row_id?: string; field?: string; label?: string }
    | null;

  if (display?.row_key && display.row_id && display.field) {
    const label = display.label || display.row_id;
    const opts = {
      rowKey: display.row_key,
      rowId: display.row_id,
      field: display.field,
      label,
    };
    for (const [, content] of Object.entries(box.outputs || {})) {
      const hit = rowReading(content, opts);
      if (hit) return hit;
    }
    for (const p of pubs) {
      if (p.box_id !== box.id) continue;
      const hit = rowReading(p.content, opts);
      if (hit) return hit;
    }
  }

  // Publication instrument: surface first numeric river.json row.
  if (box.app_id === "publish_files") {
    const pub = pubs.find((p) => p.box_id === box.id) || pubs.find((p) => p.slot === "river.json");
    if (pub && Array.isArray(pub.content)) {
      for (const row of pub.content) {
        if (!row || typeof row !== "object") continue;
        const r = row as Record<string, unknown>;
        if (typeof r.m === "number" && typeof r.name === "string") {
          return { label: r.name, value: fmtMetres(r.m) };
        }
      }
    }
  }

  // Gauge-style outputs
  for (const content of Object.values(box.outputs || {})) {
    if (!Array.isArray(content)) continue;
    for (const row of content) {
      if (!row || typeof row !== "object") continue;
      const r = row as Record<string, unknown>;
      if (r.station === "207" || r.name === "Mill Bridge") {
        if (typeof r.cm === "number") return { label: "Mill Bridge", value: fmtMetres(r.cm / 100) };
        if (typeof r.cm === "string") return { label: "Mill Bridge", value: r.cm };
        if (typeof r.m === "number") return { label: "Mill Bridge", value: fmtMetres(r.m) };
      }
    }
  }

  return null;
}

/** Compact publication lines for a publish box (content only — no raw filenames). */
export function publicationLines(box: BoxNode, pubs: Publication[]): { slot: string; lines: string[] }[] {
  const mine = pubs.filter((p) => p.box_id === box.id);
  const list = mine.length ? mine : box.app_id === "publish_files" ? pubs : [];
  return list.map((p) => {
    const lines: string[] = [];
    if (Array.isArray(p.content)) {
      for (const row of p.content) {
        if (!row || typeof row !== "object") continue;
        const r = row as Record<string, unknown>;
        if (typeof r.name === "string" && typeof r.m === "number") {
          lines.push(`${r.name} · ${fmtMetres(r.m)}`);
        } else {
          lines.push(JSON.stringify(row));
        }
      }
    } else if (p.content != null) {
      lines.push(typeof p.content === "string" ? p.content : JSON.stringify(p.content));
    }
    return { slot: p.slot, lines };
  });
}

export function cursorSeq(cursor: string): number {
  const m = /^main@(\d+)$/.exec(cursor);
  return m ? Number(m[1]) : 0;
}

export function formatSeq(cursor: string): string {
  return cursor || "main@0";
}

export function shortTime(ms: number): string {
  if (!ms) return "—";
  return new Date(ms).toLocaleTimeString("en-GB", {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

/** Soft clock for the single active ruler label. */
export function quietTime(ms: number): string {
  if (!ms) return "";
  return new Date(ms).toLocaleTimeString("en-GB", {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}
