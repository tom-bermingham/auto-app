import type { BoxNode, Edge, ExampleId, Publication, PurposeDef } from "../api/types";
import { APP_CATALOG, exampleLabel } from "../api/types";

export const NODE_W = 280;
export const NODE_H = 168;
export const NODE_H_COMPACT = 72;

/** Semantic zoom: below this, intermediaries compress; above, they expand. */
export const ZOOM_COMPRESS = 0.85;
export const ZOOM_EXPAND = 1.05;

export type BoxRole = "input" | "output" | "intermediary";

/** Short tokens that should stay uppercase in display titles. */
const TITLE_ACRONYMS = new Set(["hn", "ai", "fx", "usd", "api", "id"]);

/** Peel trailing "copy" / "(copy)" / "copy N" suffixes, counting how many. */
function peelCopySuffix(name: string): { base: string; copies: number } {
  let s = (name || "").trim();
  let copies = 0;
  while (s) {
    const numbered = /\s+copy\s+(\d+)\s*$/i.exec(s);
    if (numbered) {
      copies += Math.max(1, Number.parseInt(numbered[1], 10) || 1);
      s = s.slice(0, numbered.index).trim();
      continue;
    }
    const paren = /\s*\(copy\)\s*$/i.exec(s);
    if (paren) {
      copies += 1;
      s = s.slice(0, paren.index).trim();
      continue;
    }
    const word = /\s+copy\s*$/i.exec(s);
    if (word) {
      copies += 1;
      s = s.slice(0, word.index).trim();
      continue;
    }
    break;
  }
  return { base: s, copies };
}

/** Sentence-case a snake_case / kebab-case / lowercase identifier token. */
function humanizeIdentifier(raw: string): string {
  const trimmed = (raw || "").trim();
  if (!trimmed) return trimmed;
  if (/[A-Z]/.test(trimmed) && !/[_-]/.test(trimmed)) return trimmed;

  const parts = trimmed.split(/[_-]+/).filter(Boolean);
  if (!parts.length) return trimmed;
  if (parts.length === 1 && /[A-Z]/.test(parts[0])) return trimmed;

  return parts
    .map((part, i) => {
      const lower = part.toLowerCase();
      if (TITLE_ACRONYMS.has(lower)) return lower.toUpperCase();
      if (i === 0) return lower.charAt(0).toUpperCase() + lower.slice(1);
      return lower;
    })
    .join(" ");
}

/**
 * Display title for a box card / sheet header.
 * Humanizes snake_case even when spaces are present (comfort_windows copy),
 * and collapses repeated copy suffixes (thresholds copy copy → Thresholds copy 2).
 */
export function humanizeBoxTitle(name: string): string {
  const trimmed = (name || "").trim();
  if (!trimmed) return trimmed;

  const { base, copies } = peelCopySuffix(trimmed);
  if (!base) {
    return copies <= 1 ? "Copy" : `Copy ${copies}`;
  }

  const tokens = base.split(/\s+/).filter(Boolean);
  const humanized = tokens
    .map((token) => {
      if (/[_-]/.test(token)) return humanizeIdentifier(token);
      if (!/[A-Z]/.test(token) && tokens.length === 1) {
        return humanizeIdentifier(token);
      }
      return token;
    })
    .join(" ");

  if (copies <= 0) return humanized;
  if (copies === 1) return `${humanized} copy`;
  return `${humanized} copy ${copies}`;
}

const FIELD_LABELS: Record<string, string> = {
  location: "Location",
  min_temp_c: "Min temp (°C)",
  max_temp_c: "Max temp (°C)",
  temp_c: "Temp (°C)",
  max_wind_kmh: "Max wind (km/h)",
  min_wind_kmh: "Min wind (km/h)",
  wind_kmh: "Wind (km/h)",
  max_rain_mm: "Max rain (mm)",
  min_rain_mm: "Min rain (mm)",
  rain_mm: "Rain (mm)",
  weight_pct: "Share (%)",
  value_usd: "Value (USD)",
  cost_usd: "Cost (USD)",
};

/**
 * Display label for an input_form field key.
 * Underlying keys stay unchanged in payloads and Raw JSON.
 */
export function humanizeFieldLabel(key: string): string {
  const raw = (key || "").trim();
  if (!raw) return raw;
  if (FIELD_LABELS[raw]) return FIELD_LABELS[raw];
  // Preserve intentional labels.
  if (/\s/.test(raw) || /[A-Z]/.test(raw)) return raw;

  // Generic unit suffix cleanup: foo_bar_c → Foo bar (°C)
  const unitMatch = raw.match(
    /^(.*?)_(c|cm|m|mm|kmh|km_h|pct|usd|eur|ms|sec|s)$/i,
  );
  if (unitMatch) {
    const base = humanizeBoxTitle(unitMatch[1]);
    const unit = unitMatch[2].toLowerCase();
    const unitLabel =
      unit === "c"
        ? "°C"
        : unit === "kmh" || unit === "km_h"
          ? "km/h"
          : unit === "pct"
            ? "%"
            : unit === "usd"
              ? "USD"
              : unit === "eur"
                ? "EUR"
                : unit === "sec" || unit === "s"
                  ? "s"
                  : unit === "ms"
                    ? "ms"
                    : unit;
    return `${base} (${unitLabel})`;
  }

  return humanizeBoxTitle(raw);
}

/** Known living-example slugs → calm editorial titles. */
function humanizeExampleSlug(slug: string): string | null {
  const id = slug.trim().toLowerCase() as ExampleId;
  const known = ["coast-weather", "portfolio-pulse", "culture-radar", "river-levels", "northeast"];
  if (!known.includes(id)) return null;
  return exampleLabel(id);
}

/**
 * Calm copy for history / time-ruler messages.
 * Never leaks hyphenated example slugs or snake_case box ids as UI text.
 */
export function humanizeEventMessage(message: string, kind = ""): string {
  let msg = (message || "").replace(/\s+/g, " ").trim();
  if (!msg) {
    msg = (kind || "").replace(/[._]/g, " ").replace(/\s+/g, " ").trim();
  }
  if (!msg) return "Earlier";

  if (/non-numeric|offline/i.test(msg)) return "Couldn't update";
  if (kind === "box.failed") return "Couldn't update";

  const seeded = /^Seeded\s+(.+)$/i.exec(msg);
  if (seeded) {
    const slug = seeded[1].trim();
    const example = humanizeExampleSlug(slug);
    if (example) return `Started ${example}`;
    return `Started ${humanizeBoxTitle(slug)}`;
  }

  const started = /^Started\s+(.+)$/i.exec(msg);
  if (started) {
    const rest = started[1].trim();
    const example = humanizeExampleSlug(rest);
    if (example) return `Started ${example}`;
    if (/\s/.test(rest) || /[A-Z]/.test(rest)) return `Started ${rest}`;
    return `Started ${humanizeBoxTitle(rest)}`;
  }

  if (/^Ran\s+/i.test(msg)) {
    const target = msg.replace(/^Ran\s+/i, "").trim();
    if (/river\s*feed/i.test(target)) return "River feed updated";
    if (/gauge/i.test(target)) return "Gauge readings updated";
    if (/convert/i.test(target)) return "Convert updated";
    return `${humanizeBoxTitle(target)} updated`;
  }

  if (/publish|river feed/i.test(msg)) return "River feed updated";

  // Soft scrub: replace leftover snake_case / kebab tokens in free text.
  return msg.replace(/\b[a-z][a-z0-9]*(?:[_-][a-z0-9]+)+\b/g, (token) => {
    const example = humanizeExampleSlug(token);
    return example || humanizeBoxTitle(token);
  });
}

export function appLabel(appId: string): string {
  if (appId === "data_table") return "Table";
  const hit = APP_CATALOG.find((a) => a.id === appId);
  if (hit) return hit.label;
  switch (appId) {
    case "ai_search":
      return "Search";
    case "timer":
      return "Timer";
    default:
      return "Tool";
  }
}

export function purposeOf(appId: string): PurposeDef {
  if (appId === "data_table") {
    return {
      id: appId,
      label: "Table",
      hint: "Named rows you keep on hand",
      icon: "table",
    };
  }
  const hit = APP_CATALOG.find((a) => a.id === appId);
  if (hit) return hit;
  if (appId === "ai_search") {
    return { id: appId, label: "Search", hint: "Search the rows that feed this box", icon: "search" };
  }
  if (appId === "timer") {
    return { id: appId, label: "Timer", hint: "Tick on a quiet schedule", icon: "timer" };
  }
  return { id: appId, label: appLabel(appId), hint: "Box", icon: "transform" };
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
  if (err.trim()) {
    const short = box.execution.error.trim();
    return short.length > 42 ? `${short.slice(0, 40)}…` : short;
  }
  return "Needs attention";
}

/** Concise error detail for the dedicated status slot (never blanks the value). */
export function statusErrorDetail(box: BoxNode): string | null {
  const pill = statusErrorPill(box);
  if (!pill) return null;
  return pill.detail;
}

/**
 * Calm status-slot error for the box card.
 * Prefers a short AI-not-connected pill when OpenRouter is missing.
 */
export function statusErrorPill(
  box: BoxNode,
): { pill: string; detail: string | null } | null {
  const tone = execTone(box.execution?.status || "");
  if (tone !== "fail") return null;

  const summary = box.execution?.summary;
  const code =
    isPlainObject(summary) && typeof summary.code === "string"
      ? summary.code
      : "";
  const err = (box.execution?.error || "").trim();
  const hay = `${code} ${err}`.toLowerCase();

  if (
    code === "ai_not_configured" ||
    /ai_not_configured/.test(hay) ||
    /openrouter api key not configur/.test(hay) ||
    (/openrouter/.test(hay) && /not configur|missing|add .+key/.test(hay))
  ) {
    return { pill: "AI not connected · add OpenRouter key", detail: null };
  }

  const detail = err
    ? err.length > 72
      ? `${err.slice(0, 70)}…`
      : err
    : null;
  return { pill: "Couldn't update", detail };
}

/** Daytime hour axis labels for the 14-hour strip. */
export const DAYTIME_HOURS = [
  "07:00",
  "08:00",
  "09:00",
  "10:00",
  "11:00",
  "12:00",
  "13:00",
  "14:00",
  "15:00",
  "16:00",
  "17:00",
  "18:00",
  "19:00",
  "20:00",
] as const;

const ALLOCATION_TONES = [
  "#5a7a68",
  "#8a7355",
  "#6a7a8a",
  "#7a6a5a",
  "#5a6a7a",
  "#6a8a72",
  "#8a6a5a",
  "#5a7a8a",
];

/** Strip trailing copy suffixes for variation matching. */
export function baseTitleKey(name: string): string {
  const { base } = peelCopySuffix(name);
  return humanizeBoxTitle(base).toLowerCase();
}

/** True when `name` looks like a duplicate/variation title. */
export function isCopyTitle(name: string): boolean {
  return peelCopySuffix(name).copies > 0;
}

/** Field label without unit parenthetical — for concise diffs. */
export function shortFieldLabel(key: string): string {
  return humanizeFieldLabel(key)
    .replace(/\s*\([^)]*\)\s*$/u, "")
    .trim();
}

function isScalarValue(v: unknown): boolean {
  return (
    v == null ||
    typeof v === "string" ||
    typeof v === "number" ||
    typeof v === "boolean"
  );
}

function valuesRoughlyEqual(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (typeof a === "number" && typeof b === "number") {
    return Number.isFinite(a) && Number.isFinite(b) && Math.abs(a - b) < 1e-9;
  }
  if (typeof a === "string" && typeof b === "string") return a === b;
  if (typeof a === "boolean" && typeof b === "boolean") return a === b;
  if (a == null && b == null) return true;
  try {
    return JSON.stringify(a) === JSON.stringify(b);
  } catch {
    return false;
  }
}

/** Field-by-field diffs for form-like objects (never sums unrelated numbers). */
export function formFieldDiffLines(
  mine: Record<string, unknown>,
  theirs: Record<string, unknown>,
): string[] {
  const keys = [
    ...new Set([...Object.keys(theirs), ...Object.keys(mine)]),
  ].filter((k) => isScalarValue(mine[k]) && isScalarValue(theirs[k]));
  const lines: string[] = [];
  for (const key of keys) {
    const next = mine[key];
    const prev = theirs[key];
    if (valuesRoughlyEqual(next, prev)) continue;
    const label = shortFieldLabel(key);
    if (prev == null && next != null) {
      lines.push(`${label} set to ${formatCell(next)}`);
    } else if (next == null && prev != null) {
      lines.push(`${label} cleared`);
    } else {
      lines.push(`${label} ${formatCell(prev)} → ${formatCell(next)}`);
    }
  }
  return lines;
}

/** Count/total for quiet variation comparison on array surfaces (hours calm). */
export function numericSnapshot(content: unknown): { count: number; label: string } | null {
  if (Array.isArray(content)) {
    const n = content.length;
    if (!n) return null;
    return { count: n, label: n === 1 ? "1 hr calm" : `${n} hrs calm` };
  }
  return null;
}

/**
 * Quiet comparison line when this box is a variation of another on the canvas.
 * Forms compare field-by-field; hour lists keep the calm/hrs phrasing.
 */
export function variationDelta(
  box: BoxNode,
  allBoxes: BoxNode[],
  pubs: Publication[],
): string | null {
  if (!isCopyTitle(box.name) && !(box as { duplicated_from?: string }).duplicated_from) {
    // Prefer showing the delta on the copy, not the original.
    return null;
  }

  const key = baseTitleKey(box.name);
  const dupFrom = (box as { duplicated_from?: string }).duplicated_from;
  const original =
    (dupFrom && allBoxes.find((b) => b.id === dupFrom)) ||
    allBoxes.find(
      (b) =>
        b.id !== box.id &&
        !isCopyTitle(b.name) &&
        baseTitleKey(b.name) === key,
    );
  if (!original) return null;

  const otherTitle = humanizeBoxTitle(original.name);

  // input_form (and form-shaped values): never sum unrelated numeric fields.
  if (box.app_id === "input_form" || original.app_id === "input_form") {
    const mine = formFieldValues(box) as Record<string, unknown>;
    const theirs = formFieldValues(original) as Record<string, unknown>;
    const lines = formFieldDiffLines(mine, theirs);
    if (!lines.length) return `Same as ${otherTitle}`;
    return lines.join(", ");
  }

  const mineContent = primaryContent(box, pubs);
  const theirsContent = primaryContent(original, pubs);

  if (isPlainObject(mineContent) && isPlainObject(theirsContent)) {
    const lines = formFieldDiffLines(mineContent, theirsContent);
    if (lines.length) return lines.join(", ");
    if (valuesRoughlyEqual(mineContent, theirsContent)) {
      return `Same as ${otherTitle}`;
    }
  }

  const mine = numericSnapshot(mineContent);
  const theirs = numericSnapshot(theirsContent);
  if (!mine || !theirs) return null;

  const diff = mine.count - theirs.count;
  if (diff === 0) return `${mine.label} · same as ${otherTitle}`;
  if (diff < 0) {
    const fewer = Math.abs(diff);
    const unit = fewer === 1 ? "1 hr fewer" : `${fewer} hrs fewer`;
    return `${mine.label} · ${unit} than ${otherTitle}`;
  }
  const more = diff;
  const unit = more === 1 ? "1 hr more" : `${more} hrs more`;
  return `${mine.label} · ${unit} than ${otherTitle}`;
}

/** Concise plain-English diff between a history snapshot and the older one. */
export function historySnapshotDiff(
  newer: unknown,
  older: unknown | undefined,
): string {
  if (older === undefined) {
    return summarizeHistoryValue(newer);
  }
  if (valuesRoughlyEqual(newer, older)) return "No change";

  if (isPlainObject(newer) && isPlainObject(older)) {
    const lines = formFieldDiffLines(newer, older);
    if (lines.length) {
      if (lines.length <= 3) return lines.join(", ");
      return `${lines.slice(0, 2).join(", ")} · ${lines.length - 2} more`;
    }
    const n = Object.keys(newer).length;
    return n ? `Updated · ${n} fields` : "Updated";
  }

  if (Array.isArray(newer) && Array.isArray(older)) {
    if (newer.length !== older.length) {
      return `${older.length} → ${newer.length} items`;
    }
    return "Items updated";
  }

  if (typeof newer === "string" || typeof older === "string") {
    return "Brief updated";
  }

  return "Updated";
}

/** One-line summary when there is no older snapshot to diff against. */
export function summarizeHistoryValue(value: unknown): string {
  if (value == null) return "—";
  if (typeof value === "string") {
    const t = value.trim();
    if (!t) return "—";
    return t.length > 72 ? `${t.slice(0, 70)}…` : t;
  }
  if (Array.isArray(value)) {
    const n = value.length;
    return n === 1 ? "1 item" : `${n} items`;
  }
  if (isPlainObject(value)) {
    const entries = Object.entries(value).filter(([, v]) => isScalarValue(v));
    if (entries.length && entries.length === Object.keys(value).length) {
      return entries
        .slice(0, 3)
        .map(([k, v]) => `${shortFieldLabel(k)} ${formatCell(v)}`)
        .join(", ");
    }
    const n = Object.keys(value).length;
    return n === 1 ? "1 field" : `${n} fields`;
  }
  return formatCell(value);
}

/** Humanized key/value rows for an expanded history snapshot (no monospace). */
export function historySnapshotFields(
  value: unknown,
): { label: string; value: string }[] {
  if (value == null) return [];
  if (typeof value === "string") {
    const t = value.trim();
    return t ? [{ label: "Brief", value: t }] : [];
  }
  if (typeof value === "number" || typeof value === "boolean") {
    return [{ label: "Value", value: formatCell(value) }];
  }
  if (Array.isArray(value)) {
    if (!value.length) return [{ label: "Items", value: "0" }];
    if (value.every(isPlainObject)) {
      return value.map((row, i) => {
        const r = row as Record<string, unknown>;
        const bits = Object.entries(r)
          .filter(([, v]) => isScalarValue(v))
          .slice(0, 4)
          .map(([k, v]) => `${shortFieldLabel(k)} ${formatCell(v)}`);
        return {
          label: `Item ${i + 1}`,
          value: bits.join(" · ") || `${Object.keys(r).length} fields`,
        };
      });
    }
    return [{ label: "Items", value: String(value.length) }];
  }
  if (isPlainObject(value)) {
    const scalar = Object.entries(value).filter(([, v]) => isScalarValue(v));
    if (scalar.length === Object.keys(value).length) {
      return scalar.map(([k, v]) => ({
        label: humanizeFieldLabel(k),
        value: v == null ? "—" : formatCell(v),
      }));
    }
    return Object.entries(value).map(([k, v]) => ({
      label: humanizeFieldLabel(k),
      value:
        v == null
          ? "—"
          : isScalarValue(v)
            ? formatCell(v)
            : Array.isArray(v)
              ? `${v.length} items`
              : isPlainObject(v)
                ? `${Object.keys(v).length} fields`
                : String(v),
    }));
  }
  return [{ label: "Value", value: String(value) }];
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
    const content = primaryContent(box, pubs);
    const hit = rowReading(content, opts);
    if (hit) return hit;
    for (const [, c] of Object.entries(box.outputs || {})) {
      const fromOut = rowReading(c, opts);
      if (fromOut) return fromOut;
    }
    for (const p of pubs) {
      if (p.box_id !== box.id) continue;
      const fromPub = rowReading(p.content, opts);
      if (fromPub) return fromPub;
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

export type SeriesSurface = {
  kind: "series";
  points: number[];
  labels: string[];
  metric: string;
  current: string;
  min: string;
  max: string;
  /** Optional hover pills, e.g. "11:00 · 16.4°C · 14 km/h". */
  hoverPills?: string[];
};

export type BarsSurface = {
  kind: "bars";
  items: { label: string; value: string; ratio: number }[];
  totalItems: number;
};

export type LinksSurface = {
  kind: "links";
  items: { title: string; meta: string; url?: string }[];
  totalItems: number;
};

export type ProseSurface = {
  kind: "prose";
  text: string;
};

export type FormSurface = {
  kind: "form";
  fields: { name: string; value: string; numeric?: boolean; raw?: number }[];
};

/** 14-hour daytime strip (07:00–20:00) with lit comfort hours. */
export type HourStripSurface = {
  kind: "hour_strip";
  /** Lit hour labels within 07:00–20:00, e.g. ["10:00","11:00"]. */
  lit: string[];
  /** Headline window, e.g. "10:00 – 14:00". */
  windowLabel: string;
  /** e.g. "5 hrs calm". */
  summary: string;
};

/** Single stacked proportional allocation bar + legend. */
export type AllocationSurface = {
  kind: "allocation";
  items: { label: string; pct: number; value: string; color: string }[];
  /** Headline total, e.g. "4 holdings · 100%". */
  totalLabel: string;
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

export type BoxSurface =
  | TableSurface
  | GaugeSurface
  | SeriesSurface
  | BarsSurface
  | AllocationSurface
  | HourStripSurface
  | LinksSurface
  | ProseSurface
  | FormSurface
  | TextSurface
  | EmptySurface;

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

function isMeaningful(v: unknown): boolean {
  return contentScore(v) > 0;
}

/** Prefer box.value, then last_good_value on error, then outputs / publications. */
export function primaryContent(box: BoxNode, pubs: Publication[]): unknown {
  if (isMeaningful(box.value)) return box.value;

  const tone = execTone(box.execution?.status || "");
  if (tone === "fail" && isMeaningful(box.last_good_value)) {
    return box.last_good_value;
  }

  const outputs = box.outputs || {};
  const keys = Object.keys(outputs);
  if (keys.length) {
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

  if (isMeaningful(box.last_good_value)) return box.last_good_value;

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

/** Hourly / numeric time-series (hour + temp_c / wind_kmh / rain_mm). */
export function arrayAsSeries(rows: unknown[]): SeriesSurface | null {
  if (rows.length < 2) return null;
  const objects = rows.filter(isPlainObject) as Record<string, unknown>[];
  if (objects.length !== rows.length) return null;

  const hasHour = objects.every(
    (r) => typeof r.hour === "string" || typeof r.hour === "number",
  );
  const metricKeys = ["temp_c", "temperature", "wind_kmh", "rain_mm", "value"] as const;
  let metric: (typeof metricKeys)[number] | null = null;
  for (const key of metricKeys) {
    const count = objects.filter((r) => typeof r[key] === "number").length;
    if (count >= Math.ceil(objects.length * 0.7)) {
      metric = key;
      break;
    }
  }
  if (!metric || !hasHour) return null;

  const points = objects.map((r) => Number(r[metric!]));
  const labels = objects.map((r) => String(r.hour));
  const min = Math.min(...points);
  const max = Math.max(...points);
  const current = points[points.length - 1];
  const unit =
    metric === "temp_c" || metric === "temperature"
      ? "°C"
      : metric === "wind_kmh"
        ? " km/h"
        : metric === "rain_mm"
          ? " mm"
          : "";
  const metricLabel =
    metric === "temp_c" || metric === "temperature"
      ? "Temp"
      : metric === "wind_kmh"
        ? "Wind"
        : metric === "rain_mm"
          ? "Rain"
          : "Value";

  const hoverPills = objects.map((r) => {
    const parts: string[] = [String(r.hour)];
    if (typeof r.temp_c === "number") parts.push(`${formatCell(r.temp_c)}°C`);
    else if (typeof r.temperature === "number") parts.push(`${formatCell(r.temperature)}°C`);
    if (typeof r.wind_kmh === "number") parts.push(`${formatCell(r.wind_kmh)} km/h`);
    if (typeof r.rain_mm === "number" && r.rain_mm > 0) {
      parts.push(`${formatCell(r.rain_mm)} mm`);
    }
    if (parts.length === 1) {
      parts.push(`${formatCell(Number(r[metric!]))}${unit}`);
    }
    return parts.join(" · ");
  });

  return {
    kind: "series",
    points,
    labels,
    metric: metricLabel,
    current: `${formatCell(current)}${unit}`,
    min: `${formatCell(min)}${unit}`,
    max: `${formatCell(max)}${unit}`,
    hoverPills,
  };
}

/** Allocation / weight bars (weight_pct or similar). */
export function arrayAsBars(rows: unknown[]): BarsSurface | null {
  if (!rows.length) return null;
  const objects = rows.filter(isPlainObject) as Record<string, unknown>[];
  if (objects.length !== rows.length) return null;
  const withPct = objects.filter(
    (r) => typeof r.weight_pct === "number" || typeof r.pct === "number",
  );
  if (withPct.length < Math.ceil(objects.length * 0.6)) return null;

  const items = objects.map((r) => {
    const pct = typeof r.weight_pct === "number" ? r.weight_pct : Number(r.pct) || 0;
    const label =
      (typeof r.asset === "string" && r.asset) ||
      (typeof r.symbol === "string" && r.symbol) ||
      (typeof r.name === "string" && r.name) ||
      "Item";
    const value =
      typeof r.value_usd === "number"
        ? `${formatCell(pct)}% · $${Math.round(r.value_usd).toLocaleString("en-US")}`
        : `${formatCell(pct)}%`;
    return {
      label,
      value,
      ratio: Math.min(1, Math.max(0.03, pct / 100)),
    };
  });
  return {
    kind: "bars",
    items: items.slice(0, PREVIEW_ROWS),
    totalItems: items.length,
  };
}

/** Headlines / HN-style rows with titles and optional links. */
export function arrayAsLinks(rows: unknown[]): LinksSurface | null {
  if (!rows.length) return null;
  const objects = rows.filter(isPlainObject) as Record<string, unknown>[];
  if (objects.length !== rows.length) return null;
  const titled = objects.filter((r) => typeof r.title === "string");
  if (titled.length < Math.ceil(objects.length * 0.6)) return null;

  const items = objects.map((r) => {
    const title = String(r.title ?? "");
    const parts: string[] = [];
    if (typeof r.points === "number") parts.push(`${r.points} pts`);
    if (typeof r.author === "string") parts.push(r.author);
    if (typeof r.topic === "string") parts.push(r.topic);
    const url = typeof r.url === "string" ? r.url : undefined;
    return { title, meta: parts.join(" · "), url };
  });
  return {
    kind: "links",
    items: items.slice(0, PREVIEW_ROWS),
    totalItems: items.length,
  };
}

/** Editorial AI brief / prose string (or {text}/{content}/{markdown}). */
export function asProse(content: unknown, box: BoxNode): ProseSurface | null {
  const aiLike =
    box.app_id === "ai_prompt" ||
    box.app_id === "ai_search" ||
    /brief|folio|editorial/i.test(box.name);

  if (typeof content === "string" && content.trim()) {
    if (aiLike || content.length > 40) {
      return { kind: "prose", text: content.trim() };
    }
  }
  if (isPlainObject(content)) {
    for (const key of ["text", "content", "markdown", "brief", "reply"]) {
      const v = content[key];
      if (typeof v === "string" && v.trim()) {
        return { kind: "prose", text: v.trim() };
      }
    }
  }
  return null;
}

/** Compact form field values for input_form cards. */
export function asFormSurface(box: BoxNode, content: unknown): FormSurface | null {
  if (box.app_id !== "input_form") return null;
  const fieldsCfg = Array.isArray(box.config?.fields)
    ? (box.config.fields as { name?: string; type?: string }[])
    : [];
  const values = isPlainObject(content) ? content : {};
  if (!fieldsCfg.length && !Object.keys(values).length) {
    return { kind: "form", fields: [] };
  }
  const fields =
    fieldsCfg.length > 0
      ? fieldsCfg.map((f) => {
          const name = f.name || "field";
          const raw = values[name];
          const numeric =
            f.type === "number" || typeof raw === "number";
          return {
            name,
            value: raw == null ? (numeric ? "0" : "—") : formatCell(raw),
            numeric,
            raw: typeof raw === "number" ? raw : numeric ? Number(raw) || 0 : undefined,
          };
        })
      : Object.entries(values).map(([name, raw]) => {
          const numeric = typeof raw === "number";
          return {
            name,
            value: formatCell(raw),
            numeric,
            raw: numeric ? (raw as number) : undefined,
          };
        });
  return { kind: "form", fields: fields.slice(0, 6) };
}

function parseHourLabel(raw: unknown): string | null {
  if (typeof raw === "number" && Number.isFinite(raw)) {
    const h = Math.floor(raw);
    if (h < 0 || h > 23) return null;
    return `${String(h).padStart(2, "0")}:00`;
  }
  if (typeof raw !== "string") return null;
  const m = /^(\d{1,2}):(\d{2})$/.exec(raw.trim());
  if (!m) return null;
  const h = Number(m[1]);
  if (h < 0 || h > 23) return null;
  return `${String(h).padStart(2, "0")}:${m[2]}`;
}

function hourToIndex(label: string): number {
  const h = Number(label.slice(0, 2));
  return h;
}

/** Daytime hour strip for comfort-window style selections (07:00–20:00). */
export function arrayAsHourStrip(
  rows: unknown[],
  box?: BoxNode,
): HourStripSurface | null {
  if (!rows.length) return null;
  const objects = rows.filter(isPlainObject) as Record<string, unknown>[];
  if (objects.length !== rows.length) return null;

  const hours: string[] = [];
  for (const r of objects) {
    const label = parseHourLabel(r.hour);
    if (!label) return null;
    const idx = hourToIndex(label);
    if (idx < 7 || idx > 20) return null;
    hours.push(label);
  }

  // Prefer strip for transform/filter windows; fetch / dense curves stay series.
  const unique = [...new Set(hours)].sort(
    (a, b) => hourToIndex(a) - hourToIndex(b),
  );
  const contiguous =
    unique.length >= 2 &&
    unique.every((h, i) => {
      if (i === 0) return true;
      return hourToIndex(h) - hourToIndex(unique[i - 1]) === 1;
    });
  const isTransform = box?.app_id === "transform_data";
  const nameHint = /comfort|window/i.test(box?.name || "");
  if (box?.app_id === "fetch_data") return null;
  if (!isTransform && !nameHint && contiguous) return null;

  const first = unique[0];
  const last = unique[unique.length - 1];
  const n = unique.length;
  const windowLabel = first === last ? first : `${first} – ${last}`;
  const summary = n === 1 ? "1 hr calm" : `${n} hrs calm`;
  return {
    kind: "hour_strip",
    lit: unique,
    windowLabel,
    summary,
  };
}

/** Stacked proportional allocation bar from weight_pct / share_pct rows. */
export function arrayAsAllocation(rows: unknown[]): AllocationSurface | null {
  if (!rows.length) return null;
  const objects = rows.filter(isPlainObject) as Record<string, unknown>[];
  if (objects.length !== rows.length) return null;
  const withPct = objects.filter(
    (r) =>
      typeof r.weight_pct === "number" ||
      typeof r.share_pct === "number" ||
      typeof r.pct === "number",
  );
  if (withPct.length < Math.ceil(objects.length * 0.6)) return null;

  const items = objects.map((r, i) => {
    const pct =
      typeof r.weight_pct === "number"
        ? r.weight_pct
        : typeof r.share_pct === "number"
          ? r.share_pct
          : Number(r.pct) || 0;
    const label =
      (typeof r.asset === "string" && r.asset) ||
      (typeof r.symbol === "string" && r.symbol) ||
      (typeof r.name === "string" && r.name) ||
      "Item";
    const value = `${formatCell(pct)}%`;
    return {
      label,
      pct: Math.max(0, pct),
      value:
        typeof r.value_usd === "number"
          ? `${value} · $${Math.round(r.value_usd).toLocaleString("en-US")}`
          : value,
      color: ALLOCATION_TONES[i % ALLOCATION_TONES.length],
    };
  });
  const totalPct = items.reduce((s, it) => s + it.pct, 0);
  const n = items.length;
  const totalLabel =
    Math.abs(totalPct - 100) < 0.6
      ? `${n} holding${n === 1 ? "" : "s"} · 100%`
      : `${n} holding${n === 1 ? "" : "s"} · ${formatCell(totalPct)}%`;
  return { kind: "allocation", items, totalLabel };
}

/** Visual surface for a box card — never blank when data exists. */
export function boxSurface(
  box: BoxNode,
  pubs: Publication[],
  allBoxes: BoxNode[] = [],
): BoxSurface {
  const content = primaryContent(box, pubs);

  if (content == null) {
    const formEmpty = asFormSurface(box, {});
    if (formEmpty && Array.isArray(box.config?.fields) && (box.config.fields as unknown[]).length) {
      return formEmpty;
    }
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

  const form = asFormSurface(box, content);
  if (form && form.fields.length) return form;

  const prose = asProse(content, box);
  if (prose) return prose;

  if (Array.isArray(content)) {
    const strip = arrayAsHourStrip(content, box);
    if (strip) return strip;
    const allocation = arrayAsAllocation(content);
    if (allocation) return allocation;
    const series = arrayAsSeries(content);
    if (series) return series;
    const bars = arrayAsBars(content);
    if (bars) return bars;
    const links = arrayAsLinks(content);
    if (links) return links;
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
    // Form-like object already handled above for input_form.
    // String maps → table
    const asTable = stringMapAsTable(content);
    if (asTable) return asTable;

    // Object of arrays? take first array
    for (const v of Object.values(content)) {
      if (Array.isArray(v) && v.length) {
        const strip = arrayAsHourStrip(v, box);
        if (strip) return strip;
        const allocation = arrayAsAllocation(v);
        if (allocation) return allocation;
        const series = arrayAsSeries(v);
        if (series) return series;
        const bars = arrayAsBars(v);
        if (bars) return bars;
        const links = arrayAsLinks(v);
        if (links) return links;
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
      kind: "prose",
      text: content.slice(0, 280),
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
  if (surface.kind === "series") return surface.current;
  if (surface.kind === "hour_strip") return `${surface.windowLabel} · ${surface.summary}`;
  if (surface.kind === "allocation") return surface.totalLabel;
  if (surface.kind === "bars" && surface.items[0]) return surface.items[0].value;
  if (surface.kind === "links") return `${surface.totalItems} stories`;
  if (surface.kind === "prose") {
    const t = surface.text.trim();
    return t.length > 36 ? `${t.slice(0, 34)}…` : t || "Brief";
  }
  if (surface.kind === "form" && surface.fields[0]) {
    return surface.fields.map((f) => f.value).slice(0, 2).join(" · ");
  }
  if (surface.kind === "table") return `${surface.totalRows} rows`;
  if (surface.kind === "text") return surface.itemCount > 1 ? `${surface.itemCount} items` : "Ready";
  if (box.stale) return "Out of date";
  const note = attentionNote(box);
  if (note) return note;
  const tone = execTone(box.execution?.status || "");
  if (tone === "run") return "Updating";
  if (tone === "fail") return "Needs attention";
  return purposeOf(box.app_id).label;
}

/** Build input_form config patch with updated values (keeps fields/title intact). */
export function formConfigWithValues(
  box: BoxNode,
  values: Record<string, string | number>,
): Record<string, unknown> {
  return {
    ...(box.config ?? {}),
    values,
  };
}

function countItems(content: unknown): number {
  if (content == null) return 0;
  if (Array.isArray(content)) return content.length;
  if (typeof content === "string") return content.trim() ? 1 : 0;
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
    value: box.value ?? null,
    last_good_value: box.last_good_value ?? null,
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
  if (box.execution) {
    jsonSource.execution = box.execution;
  }

  return {
    title: humanizeBoxTitle(box.name),
    itemCount,
    table,
    json: JSON.stringify(jsonSource, null, 2),
    source: jsonSource,
  };
}

/** Friendly transform purpose line for expanded intermediaries. */
export function transformSummary(box: BoxNode): string | null {
  if (box.app_id !== "transform_data") return null;
  if (box.config?.mode === "fx_allocation") return "Holdings × rates → allocation";
  const expr = box.config?.expression;
  if (typeof expr === "string" && /cm\s*\/\s*100/.test(expr)) {
    return "Centimetres → metres";
  }
  if (typeof box.config?.filter === "string") return "Keep matching rows";
  if (typeof expr === "string" && expr.trim() && expr.trim() !== ".") {
    return "Reshape inputs";
  }
  return "Transform";
}

/** Plain-language summary of a typed assistant proposal. */
export function proposalPlainLanguage(kind: string, payload: Record<string, unknown>): string {
  switch (kind) {
    case "add_box": {
      const name = typeof payload.name === "string" ? payload.name : "a box";
      const app = typeof payload.app_id === "string" ? purposeOf(payload.app_id).label : "tool";
      return `Add ${app.toLowerCase()} “${name}”`;
    }
    case "update_box": {
      const name = typeof payload.name === "string" ? payload.name : null;
      return name ? `Update “${name}”` : "Update a box";
    }
    case "add_edge":
      return "Connect boxes";
    default:
      return "Proposed change";
  }
}

/** Current field values for an input_form box (from value / outputs). */
export function formFieldValues(box: BoxNode): Record<string, string | number> {
  const content = primaryContent(box, []);
  const src = isPlainObject(content) ? content : {};
  const fields = Array.isArray(box.config?.fields)
    ? (box.config.fields as { name?: string; type?: string }[])
    : [];
  const out: Record<string, string | number> = {};
  if (fields.length) {
    for (const f of fields) {
      const name = f.name;
      if (!name) continue;
      const raw = src[name];
      if (typeof raw === "number") out[name] = raw;
      else if (typeof raw === "string") out[name] = raw;
      else if (raw == null) out[name] = f.type === "number" ? 0 : "";
      else out[name] = String(raw);
    }
    return out;
  }
  for (const [k, v] of Object.entries(src)) {
    if (typeof v === "number" || typeof v === "string") out[k] = v;
  }
  return out;
}
