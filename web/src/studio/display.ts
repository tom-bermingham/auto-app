import type { BoxNode, Edge, Publication, PurposeDef } from "../api/types";
import { APP_CATALOG } from "../api/types";

export const NODE_W = 248;
export const NODE_H = 148;
export const NODE_H_COMPACT = 72;

/** Semantic zoom: below this, intermediaries compress; above, they expand. */
export const ZOOM_COMPRESS = 0.85;
export const ZOOM_EXPAND = 1.05;

export type BoxRole = "input" | "output" | "intermediary";

export function appLabel(appId: string): string {
  const hit = APP_CATALOG.find((a) => a.id === appId);
  if (hit) return hit.label;
  switch (appId) {
    case "ai_search":
      return "AI";
    case "timer":
      return "Timer";
    default:
      return "Tool";
  }
}

export function purposeOf(appId: string): PurposeDef {
  const hit = APP_CATALOG.find((a) => a.id === appId);
  if (hit) return hit;
  if (appId === "ai_search") {
    return { id: appId, label: "AI", hint: "Search across upstream rows", icon: "ai" };
  }
  if (appId === "timer") {
    return { id: appId, label: "Timer", hint: "Tick on a quiet schedule", icon: "timer" };
  }
  return { id: appId, label: appLabel(appId), hint: "Instrument", icon: "transform" };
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

/** Classify box from DAG: inputs (no inbound), outputs (no outbound or publishes), else intermediary. */
export function classifyRole(
  box: BoxNode,
  edges: Edge[],
  pubs: Publication[],
): BoxRole {
  const inbound = edges.some((e) => e.dst_box_id === box.id);
  const outbound = edges.some((e) => e.src_box_id === box.id);
  const publishes =
    box.app_id === "publish_files" || pubs.some((p) => p.box_id === box.id);
  if (!inbound) return "input";
  if (!outbound || publishes) return "output";
  return "intermediary";
}

/** Smooth 0→1 detail for intermediaries from continuous zoom (no abrupt jump). */
export function intermediaryDetail(zoom: number): number {
  if (zoom <= ZOOM_COMPRESS) return 0;
  if (zoom >= ZOOM_EXPAND) return 1;
  const t = (zoom - ZOOM_COMPRESS) / (ZOOM_EXPAND - ZOOM_COMPRESS);
  // smoothstep
  return t * t * (3 - 2 * t);
}

export function roleDetail(role: BoxRole, zoom: number): number {
  if (role === "input" || role === "output") return 1;
  return intermediaryDetail(zoom);
}

export type TableSurface = {
  kind: "table";
  columns: string[];
  rows: string[][];
  totalRows: number;
};

export type GaugeItem = {
  label: string;
  value: string;
  /** 0–1 fill for the level bar */
  ratio: number;
};

export type GaugeSurface = {
  kind: "gauges";
  items: GaugeItem[];
  totalItems: number;
};

export type TextSurface = {
  kind: "text";
  preview: string;
  itemCount: number;
};

export type EmptySurface = {
  kind: "empty";
  hint: string;
};

export type BoxSurface = TableSurface | GaugeSurface | TextSurface | EmptySurface;

export type ExactView = {
  title: string;
  itemCount: number;
  table: { columns: string[]; rows: string[][] } | null;
  json: string;
  source: unknown;
};

const PREVIEW_ROWS = 4;

function isPlainObject(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === "object" && !Array.isArray(v);
}

/** Prefer the richest output blob, then publications for publish boxes. */
export function primaryContent(box: BoxNode, pubs: Publication[]): unknown {
  const outputs = box.outputs || {};
  const keys = Object.keys(outputs);
  if (keys.length) {
    // Prefer array / map payloads over empty objects
    let best: unknown = outputs[keys[0]];
    let score = contentScore(best);
    for (const k of keys.slice(1)) {
      const s = contentScore(outputs[k]);
      if (s > score) {
        best = outputs[k];
        score = s;
      }
    }
    if (score > 0) return best;
  }
  if (box.app_id === "publish_files" || pubs.some((p) => p.box_id === box.id)) {
    const mine = pubs.filter((p) => p.box_id === box.id);
    const list = mine.length ? mine : pubs;
    if (list.length === 1) return list[0].content;
    if (list.length > 1) {
      const obj: Record<string, unknown> = {};
      for (const p of list) obj[p.slot] = p.content;
      return obj;
    }
  }
  return null;
}

function contentScore(v: unknown): number {
  if (v == null) return 0;
  if (Array.isArray(v)) return v.length + 10;
  if (isPlainObject(v)) return Object.keys(v).length + 5;
  if (typeof v === "string") return v.length > 0 ? 3 : 0;
  if (typeof v === "number" || typeof v === "boolean") return 2;
  return 1;
}

function stringMapAsTable(obj: Record<string, unknown>): TableSurface | null {
  const entries = Object.entries(obj);
  if (!entries.length) return null;
  // Homogeneous string/number map → two-column table
  if (entries.every(([, v]) => typeof v === "string" || typeof v === "number")) {
    const rows = entries.map(([k, v]) => [k, String(v)]);
    return {
      kind: "table",
      columns: ["id", "name"],
      rows: rows.slice(0, PREVIEW_ROWS),
      totalRows: rows.length,
    };
  }
  return null;
}

function arrayAsTable(rows: unknown[]): TableSurface | null {
  if (!rows.length) return null;
  const objects = rows.filter(isPlainObject) as Record<string, unknown>[];
  if (objects.length !== rows.length) return null;
  const colSet = new Set<string>();
  for (const r of objects) {
    for (const k of Object.keys(r)) colSet.add(k);
  }
  const columns = [...colSet];
  if (!columns.length) return null;
  const formatted = objects.map((r) =>
    columns.map((c) => formatCell(r[c])),
  );
  return {
    kind: "table",
    columns,
    rows: formatted.slice(0, PREVIEW_ROWS),
    totalRows: formatted.length,
  };
}

function formatCell(v: unknown): string {
  if (v == null) return "";
  if (typeof v === "number") {
    if (!Number.isFinite(v)) return String(v);
    if (Number.isInteger(v)) return String(v);
    return v.toFixed(2).replace(/\.?0+$/, "");
  }
  if (typeof v === "boolean") return v ? "yes" : "no";
  if (typeof v === "string") return v;
  return JSON.stringify(v);
}

function looksNumericRows(rows: unknown[]): boolean {
  if (!rows.length) return false;
  let numeric = 0;
  for (const row of rows) {
    if (!isPlainObject(row)) return false;
    if (typeof row.m === "number" || typeof row.cm === "number") numeric++;
    else if (typeof row.cm === "string") numeric++; // offline still a reading row
  }
  return numeric >= Math.ceil(rows.length * 0.5);
}

function arrayAsGauges(rows: unknown[]): GaugeSurface | null {
  if (!looksNumericRows(rows)) return null;
  const items: GaugeItem[] = [];
  let maxM = 1.2;
  for (const row of rows) {
    if (!isPlainObject(row)) continue;
    let metres: number | null = null;
    let rawLabel = "";
    if (typeof row.name === "string") rawLabel = row.name;
    else if (typeof row.station === "string" || typeof row.station === "number") {
      rawLabel = String(row.station);
    }
    if (typeof row.m === "number") metres = row.m;
    else if (typeof row.cm === "number") metres = row.cm / 100;
    else if (typeof row.cm === "string") {
      items.push({ label: rawLabel || "Reading", value: row.cm, ratio: 0 });
      continue;
    }
    if (metres == null) continue;
    maxM = Math.max(maxM, metres * 1.15);
    items.push({
      label: rawLabel || "Reading",
      value: fmtMetres(metres),
      ratio: 0, // filled below
    });
  }
  for (const it of items) {
    if (it.value.endsWith(" m")) {
      const n = parseFloat(it.value);
      it.ratio = Number.isFinite(n) ? Math.min(1, Math.max(0.04, n / maxM)) : 0;
    }
  }
  if (!items.length) return null;
  return {
    kind: "gauges",
    items: items.slice(0, PREVIEW_ROWS),
    totalItems: items.length,
  };
}

function enrichStationLabels(
  surface: GaugeSurface,
  box: BoxNode,
  allBoxes: BoxNode[],
): GaugeSurface {
  // If labels look like station ids, try Stations map from sibling input.
  const stationsBox = allBoxes.find((b) => b.app_id === "asset_table" && b.name === "Stations");
  const mapContent = stationsBox ? primaryContent(stationsBox, []) : null;
  if (!isPlainObject(mapContent)) return surface;
  const map = mapContent as Record<string, unknown>;
  return {
    ...surface,
    items: surface.items.map((it) => {
      const name = map[it.label];
      if (typeof name === "string") return { ...it, label: name };
      return it;
    }),
  };
}

/** Visual surface for a box card — never blank when data exists. */
export function boxSurface(
  box: BoxNode,
  pubs: Publication[],
  allBoxes: BoxNode[] = [],
): BoxSurface {
  const content = primaryContent(box, pubs);

  if (content == null) {
    const reading = primaryReading(box, pubs);
    if (reading) {
      return {
        kind: "gauges",
        items: [{ label: reading.label, value: reading.value, ratio: 0.45 }],
        totalItems: 1,
      };
    }
    return { kind: "empty", hint: "No data yet" };
  }

  if (Array.isArray(content)) {
    const gauges = arrayAsGauges(content);
    if (gauges) {
      return enrichStationLabels(gauges, box, allBoxes);
    }
    const table = arrayAsTable(content);
    if (table) return table;
    return {
      kind: "text",
      preview: content
        .slice(0, 3)
        .map((x) => (typeof x === "string" ? x : JSON.stringify(x)))
        .join("\n"),
      itemCount: content.length,
    };
  }

  if (isPlainObject(content)) {
    // Nested single-key wrapper like { "stations.json": {…} } already unwrapped by primaryContent
    // when that is the value. If this is a string map, table it.
    const asTable = stringMapAsTable(content);
    if (asTable) return asTable;

    // Object of arrays? take first array
    for (const v of Object.values(content)) {
      if (Array.isArray(v) && v.length) {
        const gauges = arrayAsGauges(v);
        if (gauges) return enrichStationLabels(gauges, box, allBoxes);
        const table = arrayAsTable(v);
        if (table) return table;
      }
      if (isPlainObject(v)) {
        const nested = stringMapAsTable(v);
        if (nested) return nested;
      }
    }

    // Structured config-ish object → calm text preview
    const keys = Object.keys(content);
    return {
      kind: "text",
      preview: keys
        .slice(0, 4)
        .map((k) => `${k}: ${formatCell(content[k])}`)
        .join("\n"),
      itemCount: keys.length,
    };
  }

  if (typeof content === "string") {
    return {
      kind: "text",
      preview: content.slice(0, 240),
      itemCount: 1,
    };
  }

  return {
    kind: "text",
    preview: String(content),
    itemCount: 1,
  };
}

/** Compact cue when intermediary is zoomed out. */
export function compactCue(box: BoxNode, pubs: Publication[], surface: BoxSurface): string {
  const reading = primaryReading(box, pubs);
  if (reading) return reading.value;
  if (surface.kind === "gauges" && surface.items[0]) return surface.items[0].value;
  if (surface.kind === "table") return `${surface.totalRows} rows`;
  if (surface.kind === "text") return surface.itemCount > 1 ? `${surface.itemCount} items` : "Ready";
  const note = attentionNote(box);
  if (note) return note;
  const tone = execTone(box.execution?.status || "");
  if (tone === "run") return "Running";
  if (tone === "fail") return "Needs attention";
  return purposeOf(box.app_id).label;
}

function countItems(content: unknown): number {
  if (content == null) return 0;
  if (Array.isArray(content)) return content.length;
  if (isPlainObject(content)) {
    if (Object.values(content).every((v) => typeof v === "string" || typeof v === "number")) {
      return Object.keys(content).length;
    }
    let n = 0;
    for (const v of Object.values(content)) {
      if (Array.isArray(v)) n += v.length;
      else if (isPlainObject(v)) n += Object.keys(v).length;
      else n += 1;
    }
    return n || Object.keys(content).length;
  }
  return 1;
}

function fullTable(content: unknown): { columns: string[]; rows: string[][] } | null {
  if (Array.isArray(content)) {
    const t = arrayAsTable(content);
    if (!t) return null;
    // rebuild without preview limit
    const objects = content.filter(isPlainObject) as Record<string, unknown>[];
    const columns = t.columns;
    return {
      columns,
      rows: objects.map((r) => columns.map((c) => formatCell(r[c]))),
    };
  }
  if (isPlainObject(content)) {
    const map = stringMapAsTable(content);
    if (map) {
      return {
        columns: map.columns,
        rows: Object.entries(content).map(([k, v]) => [k, String(v)]),
      };
    }
    for (const v of Object.values(content)) {
      if (Array.isArray(v)) {
        const inner = fullTable(v);
        if (inner) return inner;
      }
      if (isPlainObject(v)) {
        const nested = stringMapAsTable(v);
        if (nested) {
          return {
            columns: nested.columns,
            rows: Object.entries(v).map(([k, val]) => [k, String(val)]),
          };
        }
      }
    }
  }
  return null;
}

/** Exact untruncated data for the Data view. */
export function exactView(box: BoxNode, pubs: Publication[]): ExactView {
  const content = primaryContent(box, pubs);
  const mine = pubs.filter((p) => p.box_id === box.id);
  const pubPayload =
    mine.length === 1
      ? mine[0].content
      : mine.length > 1
        ? Object.fromEntries(mine.map((p) => [p.slot, p.content]))
        : null;

  // Table prefers the richest unwrapped payload; JSON shows complete outputs + pubs.
  const tableSource = content ?? pubPayload;
  const table = fullTable(tableSource);
  const itemCount = table
    ? table.rows.length
    : countItems(tableSource ?? box.outputs ?? {});

  const jsonSource: Record<string, unknown> = {
    outputs: box.outputs ?? {},
  };
  if (mine.length) {
    jsonSource.publications = Object.fromEntries(mine.map((p) => [p.slot, p.content]));
  } else if (box.app_id === "publish_files" && pubs.length) {
    jsonSource.publications = Object.fromEntries(pubs.map((p) => [p.slot, p.content]));
  }
  if (box.config && Object.keys(box.config).length) {
    jsonSource.config = box.config;
  }

  return {
    title: box.name,
    itemCount,
    table,
    json: JSON.stringify(jsonSource, null, 2),
    source: jsonSource,
  };
}

/** Friendly transform purpose line for expanded intermediaries. */
export function transformSummary(box: BoxNode): string | null {
  if (box.app_id !== "transform_data") return null;
  const expr = box.config?.expression;
  if (typeof expr === "string" && /cm\s*\/\s*100/.test(expr)) {
    return "Centimetres → metres";
  }
  if (typeof box.config?.filter === "string") return "Filter & project rows";
  if (typeof expr === "string" && expr.trim() && expr.trim() !== ".") {
    return "Reshape inputs";
  }
  return "Transform";
}
