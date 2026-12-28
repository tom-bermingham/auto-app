import type {
  BoxHistoryEntry,
  BoxNode,
  Edge,
  ExampleId,
  Publication,
  PurposeDef,
} from "../api/types";
import { APP_CATALOG, exampleLabel } from "../api/types";

export const NODE_W = 280;
export const NODE_H = 168;
export const NODE_H_COMPACT = 72;

/**
 * Semantic zoom: intermediaries go compact below this zoom.
 * Default fit (~70%–90%, typically ~82%) stays above so full instruments render.
 */
export const ZOOM_COMPRESS = 0.65;
/** Above this zoom, intermediary detail is fully expanded. */
export const ZOOM_EXPAND = 0.78;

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

/** Hour-count label for strips / variation deltas — "calm" only when titled comfort. */
export function hourCountLabel(n: number, title = ""): string {
  const calm = /comfort/i.test(title);
  if (n === 1) return calm ? "1 hr calm" : "1 hr";
  return calm ? `${n} hrs calm` : `${n} hrs`;
}

/** Count/total for quiet variation comparison on array surfaces (hours). */
export function numericSnapshot(
  content: unknown,
  title = "",
): { count: number; label: string } | null {
  if (Array.isArray(content)) {
    const n = content.length;
    if (!n) return null;
    return { count: n, label: hourCountLabel(n, title) };
  }
  return null;
}

/**
 * Quiet comparison line when this box is a variation of another on the canvas.
 * Forms compare field-by-field; hour lists keep hrs (calm only for comfort titles).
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

  const mine = numericSnapshot(mineContent, box.name);
  const theirs = numericSnapshot(theirsContent, original.name);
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

function historyValueKey(value: unknown): string {
  try {
    return JSON.stringify(value) ?? "null";
  } catch {
    return "unserializable";
  }
}

/** Build a client-side history snapshot for the in-session trail. */
export function makeSessionHistoryEntry(
  value: unknown,
  opts?: { status?: string; timestamp?: number; seq?: number; error?: string },
): BoxHistoryEntry {
  const timestamp = opts?.timestamp ?? Date.now();
  return {
    // Negative seq avoids colliding with authoritative server sequence numbers.
    seq: opts?.seq ?? -timestamp,
    timestamp,
    status: opts?.status || "succeeded",
    value,
    ...(opts?.error ? { error: opts.error } : {}),
  };
}

/**
 * Merge server box history with in-session snapshots.
 * Server rows win on conflicts; session fills gaps (e.g. reactive downstream
 * recomputes that the backend has not yet recorded as separate history entries).
 * Newest-first; deduped by seq (server) and by value fingerprint.
 */
export function mergeBoxHistoryEntries(
  server: BoxHistoryEntry[],
  session: BoxHistoryEntry[],
): BoxHistoryEntry[] {
  const out: BoxHistoryEntry[] = [];
  const seenSeq = new Set<number>();
  const seenValue = new Set<string>();

  const push = (entry: BoxHistoryEntry) => {
    if (entry.seq > 0) {
      if (seenSeq.has(entry.seq)) return;
      seenSeq.add(entry.seq);
    }
    const vk = historyValueKey(entry.value);
    if (seenValue.has(vk)) return;
    seenValue.add(vk);
    out.push(entry);
  };

  for (const e of server) push(e);
  for (const e of session) push(e);
  out.sort((a, b) => b.timestamp - a.timestamp || b.seq - a.seq);
  return out;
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
  if (zoom < ZOOM_COMPRESS) return 0;
  if (zoom >= ZOOM_EXPAND) return 1;
  const t = (zoom - ZOOM_COMPRESS) / (ZOOM_EXPAND - ZOOM_COMPRESS);
  // smoothstep
  return t * t * (3 - 2 * t);
}

/** Compact overview mode when zoomed out below the compress threshold. */
export function isCompactZoom(zoom: number): boolean {
  return zoom < ZOOM_COMPRESS;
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
  /** e.g. "5 hrs" or "5 hrs calm" when the title mentions comfort. */
  summary: string;
};

/** Single stacked proportional allocation bar + legend. */
export type AllocationSurface = {
  kind: "allocation";
  items: { label: string; pct: number; value: string; color: string }[];
  /** Headline total, e.g. "4 holdings · 100%". */
  totalLabel: string;
};

/** Editorial headline number for a single aggregate / scalar metric. */
export type MetricSurface = {
  kind: "metric";
  headline: string;
  subtitle: string;
};

/** Headline total + compact money list (bills, spend rows). */
export type ListTotalSurface = {
  kind: "list_total";
  total: string;
  countLabel: string;
  rows: {
    label: string;
    amount: string;
    cue?: string;
    cueTone?: "ok" | "warn" | "mute";
  }[];
  totalRows: number;
};

/** Explicit per-hour OK / Not OK slots for a small targeted hour set. */
export type HourStatusSurface = {
  kind: "hour_status";
  summary: string;
  hours: { hour: string; ok: boolean; hover?: string }[];
};

/** Value-vs-target rows with a shared track, target tick, and value marker. */
export type TargetMarkSurface = {
  kind: "target_mark";
  summary: string;
  items: {
    label: string;
    valueLabel: string;
    targetLabel: string;
    ok: boolean;
    valueRatio: number;
    targetRatio: number;
  }[];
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

type SurfaceCore =
  | TableSurface
  | GaugeSurface
  | SeriesSurface
  | BarsSurface
  | AllocationSurface
  | HourStripSurface
  | HourStatusSurface
  | MetricSurface
  | ListTotalSurface
  | TargetMarkSurface
  | LinksSurface
  | ProseSurface
  | FormSurface
  | TextSurface
  | EmptySurface;

/** Optional quiet note when an explicit config.display cannot render. */
export type BoxSurface = SurfaceCore & { displayNote?: string };

/** Canonical visual hint — must stay 1-to-1 with backend `config.display`. */
export const DISPLAY_MODES = [
  "auto",
  "metric",
  "list_total",
  "hour_status",
  "target_gauge",
  "allocation",
  "sparkline",
  "prose",
  "table",
] as const;

export type DisplayMode = (typeof DISPLAY_MODES)[number];

const DISPLAY_MODE_SET = new Set<string>(DISPLAY_MODES);

/** Read a canonical display mode from config.display (string only). */
export function displayModeOf(box: BoxNode): DisplayMode {
  const raw = box.config?.display;
  if (typeof raw !== "string") return "auto";
  const mode = raw.trim().toLowerCase();
  if (DISPLAY_MODE_SET.has(mode)) return mode as DisplayMode;
  return "auto";
}

function withDisplayNote(surface: SurfaceCore, note?: string): BoxSurface {
  if (!note) return surface;
  return { ...surface, displayNote: note };
}

function displayMismatchNote(mode: DisplayMode): string {
  switch (mode) {
    case "metric":
      return 'Display "metric" needs a number or total';
    case "list_total":
      return 'Display "list_total" needs labeled amount rows';
    case "hour_status":
      return 'Display "hour_status" needs hour rows';
    case "target_gauge":
      return 'Display "target_gauge" needs a value and target column';
    case "allocation":
      return 'Display "allocation" needs share or weight columns';
    case "sparkline":
      return 'Display "sparkline" needs an hourly numeric series';
    case "prose":
      return 'Display "prose" needs text';
    case "table":
      return 'Display "table" needs rows or a map';
    default:
      return "";
  }
}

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

/** Keys allowed on the unified API / run error envelope. */
const ERROR_ENVELOPE_KEYS = new Set([
  "code",
  "message",
  "box",
  "field",
  "error",
  "allowed",
  "errors",
]);

/**
 * True when `v` is a `{ code, message, … }` error envelope — not box data.
 * Used so a first-run failure does not render as a 2-row "Data" table.
 */
function isErrorEnvelope(v: unknown): boolean {
  if (!isPlainObject(v)) return false;
  if (typeof v.code !== "string" || typeof v.message !== "string") return false;
  const keys = Object.keys(v);
  return keys.length >= 2 && keys.every((k) => ERROR_ENVELOPE_KEYS.has(k));
}

/** Prefer box.value, then last_good_value on error, then outputs / publications. */
export function primaryContent(box: BoxNode, pubs: Publication[]): unknown {
  const tone = execTone(box.execution?.status || "");
  // On fail, skip a value that is just the error envelope — keep last_good instead.
  const valueUsable =
    isMeaningful(box.value) && !(tone === "fail" && isErrorEnvelope(box.value));
  if (valueUsable) return box.value;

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
    if (score > 0 && !(tone === "fail" && isErrorEnvelope(best))) return best;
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
export function arrayAsSeries(
  rows: unknown[],
  opts: { forced?: boolean } = {},
): SeriesSurface | null {
  if (rows.length < 2) return null;
  const objects = rows.filter(isPlainObject) as Record<string, unknown>[];
  if (objects.length !== rows.length) return null;

  const hasHour = objects.every(
    (r) => typeof r.hour === "string" || typeof r.hour === "number",
  );
  const metricKeys = ["temp_c", "temperature", "wind_kmh", "rain_mm", "value"] as const;
  let metric: string | null = null;
  for (const key of metricKeys) {
    const count = objects.filter((r) => typeof r[key] === "number").length;
    if (count >= Math.ceil(objects.length * 0.7)) {
      metric = key;
      break;
    }
  }
  if (!metric && opts.forced && hasHour) {
    // Forced sparkline: first numeric column present on most rows.
    const keyCounts = new Map<string, number>();
    for (const r of objects) {
      for (const [k, v] of Object.entries(r)) {
        if (k === "hour") continue;
        if (typeof v === "number" && Number.isFinite(v)) {
          keyCounts.set(k, (keyCounts.get(k) || 0) + 1);
        }
      }
    }
    let best: string | null = null;
    let bestN = 0;
    for (const [k, n] of keyCounts) {
      if (n > bestN) {
        best = k;
        bestN = n;
      }
    }
    if (best && bestN >= Math.ceil(objects.length * 0.7)) metric = best;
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

/** Editorial AI brief / prose string (or {text}/{content}/{markdown}/{summary}). */
export function asProse(
  content: unknown,
  box: BoxNode,
  opts: { forced?: boolean } = {},
): ProseSurface | null {
  const aiLike =
    box.app_id === "ai_prompt" ||
    box.app_id === "ai_search" ||
    /brief|folio|editorial/i.test(box.name);

  if (typeof content === "string" && content.trim()) {
    if (opts.forced || aiLike || content.length > 40) {
      return { kind: "prose", text: content.trim() };
    }
  }
  if (isPlainObject(content)) {
    for (const key of ["text", "content", "markdown", "brief", "summary", "reply"]) {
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

const LABEL_KEYS = [
  "name",
  "title",
  "item",
  "bill",
  "label",
  "description",
  "asset",
  "symbol",
  "product",
] as const;

const MONEY_AMOUNT_KEYS = [
  "amount",
  "cost",
  "cost_usd",
  "price",
  "value_usd",
  "spend",
  "balance",
] as const;

const AGGREGATE_VALUE_KEYS = [
  "total",
  "sum",
  "sum_amount",
  "total_amount",
  "amount",
  "value",
  "avg",
  "average",
  "mean",
  "min",
  "max",
  "count",
] as const;

const HOUR_STATUS_KEYS = ["ok", "pass", "rideable", "go", "good", "status"] as const;

const TARGET_VALUE_KEYS = [
  "price",
  "current",
  "current_price",
  "rate",
  "actual",
  "value",
] as const;

const TARGET_LIMIT_KEYS = [
  "target",
  "target_price",
  "limit",
  "max_price",
  "budget",
  "goal",
  "threshold",
] as const;

const MONEY_HINT =
  /amount|cost|price|usd|total|bill|spend|balance|budget|fee|payment/i;

/** Format a number as currency when the key/title suggests money. */
export function formatMetricNumber(
  n: number,
  opts: { money?: boolean; key?: string; title?: string } = {},
): string {
  if (!Number.isFinite(n)) return String(n);
  const money =
    opts.money === true ||
    MONEY_HINT.test(opts.key || "") ||
    MONEY_HINT.test(opts.title || "");
  if (money) {
    const abs = Math.abs(n);
    const formatted = abs.toLocaleString("en-US", {
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
    });
    return n < 0 ? `-$${formatted}` : `$${formatted}`;
  }
  if (Number.isInteger(n)) return n.toLocaleString("en-US");
  return n.toLocaleString("en-US", {
    minimumFractionDigits: 0,
    maximumFractionDigits: 2,
  });
}

function pickStringField(
  row: Record<string, unknown>,
  keys: readonly string[],
): string | null {
  for (const key of keys) {
    const v = row[key];
    if (typeof v === "string" && v.trim()) return v.trim();
  }
  return null;
}

function pickNumberField(
  row: Record<string, unknown>,
  keys: readonly string[],
): { key: string; value: number } | null {
  for (const key of keys) {
    const v = row[key];
    if (typeof v === "number" && Number.isFinite(v)) return { key, value: v };
  }
  return null;
}

function looksLikeAllocationRow(row: Record<string, unknown>): boolean {
  return (
    typeof row.weight_pct === "number" ||
    typeof row.share_pct === "number" ||
    typeof row.pct === "number"
  );
}

function looksLikeHourRow(row: Record<string, unknown>): boolean {
  return parseHourLabel(row.hour) != null;
}

function coerceHourOk(raw: unknown): boolean | null {
  if (typeof raw === "boolean") return raw;
  if (typeof raw === "number") return raw !== 0;
  if (typeof raw !== "string") return null;
  const s = raw.trim().toLowerCase();
  if (!s) return null;
  if (["ok", "pass", "yes", "true", "go", "good", "rideable", "y"].includes(s)) {
    return true;
  }
  if (
    ["not ok", "fail", "no", "false", "bad", "skip", "n", "blocked"].includes(s)
  ) {
    return false;
  }
  return null;
}

function rowHourStatus(row: Record<string, unknown>): boolean | null {
  for (const key of HOUR_STATUS_KEYS) {
    if (!(key in row)) continue;
    const coerced = coerceHourOk(row[key]);
    if (coerced != null) return coerced;
  }
  return null;
}

function hourHoverPill(row: Record<string, unknown>): string | undefined {
  const parts: string[] = [];
  if (typeof row.temp_c === "number") parts.push(`${formatCell(row.temp_c)}°C`);
  else if (typeof row.temperature === "number") {
    parts.push(`${formatCell(row.temperature)}°C`);
  }
  if (typeof row.wind_kmh === "number") {
    parts.push(`${formatCell(row.wind_kmh)} km/h`);
  }
  if (typeof row.rain_mm === "number") {
    parts.push(`${formatCell(row.rain_mm)} mm`);
  }
  if (!parts.length) {
    for (const [k, v] of Object.entries(row)) {
      if (k === "hour" || HOUR_STATUS_KEYS.includes(k as (typeof HOUR_STATUS_KEYS)[number])) {
        continue;
      }
      if (typeof v === "number" && Number.isFinite(v)) {
        parts.push(`${shortFieldLabel(k)} ${formatCell(v)}`);
      }
      if (parts.length >= 3) break;
    }
  }
  return parts.length ? parts.join(" · ") : undefined;
}

/** Immediate upstream boxes whose primary content is hour-keyed rows. */
export function upstreamHourSources(
  box: BoxNode,
  allBoxes: BoxNode[],
  edges: Edge[],
  pubs: Publication[] = [],
): { box: BoxNode; hours: string[]; rows: Record<string, unknown>[] }[] {
  const inbound = edges.filter((e) => e.dst_box_id === box.id);
  const out: { box: BoxNode; hours: string[]; rows: Record<string, unknown>[] }[] =
    [];
  for (const edge of inbound) {
    const src = allBoxes.find((b) => b.id === edge.src_box_id);
    if (!src) continue;
    const content = primaryContent(src, pubs);
    if (!Array.isArray(content) || !content.length) continue;
    const objects = content.filter(isPlainObject) as Record<string, unknown>[];
    if (objects.length !== content.length) continue;
    const hours: string[] = [];
    let allHours = true;
    for (const r of objects) {
      const label = parseHourLabel(r.hour);
      if (!label) {
        allHours = false;
        break;
      }
      hours.push(label);
    }
    if (!allHours) continue;
    const unique = [...new Set(hours)].sort(
      (a, b) => hourToIndex(a) - hourToIndex(b),
    );
    out.push({ box: src, hours: unique, rows: objects });
  }
  return out;
}

function dueCue(
  row: Record<string, unknown>,
): { cue: string; cueTone: "ok" | "warn" | "mute" } | null {
  if (typeof row.days_until === "number" && Number.isFinite(row.days_until)) {
    const d = Math.trunc(row.days_until);
    if (d < 0) return { cue: "Overdue", cueTone: "warn" };
    if (d === 0) return { cue: "Today", cueTone: "ok" };
    return { cue: `in ${d}d`, cueTone: "mute" };
  }
  if (typeof row.due === "string" && row.due.trim()) {
    const raw = row.due.trim();
    const iso = /^(\d{4})-(\d{2})-(\d{2})/.exec(raw);
    if (iso) {
      const dt = new Date(`${iso[1]}-${iso[2]}-${iso[3]}T12:00:00`);
      if (!Number.isNaN(dt.getTime())) {
        return {
          cue: dt.toLocaleDateString("en-GB", {
            day: "numeric",
            month: "short",
          }),
          cueTone: "mute",
        };
      }
    }
    return { cue: raw, cueTone: "mute" };
  }
  if (typeof row.due === "number" && Number.isFinite(row.due)) {
    // Treat numeric due as days_until when small-ish.
    if (Math.abs(row.due) <= 366) {
      return dueCue({ ...row, days_until: row.due });
    }
  }
  return null;
}

function isAggregateObject(obj: Record<string, unknown>): boolean {
  const keys = Object.keys(obj);
  if (!keys.length) return false;
  if (!keys.every((k) => isScalarValue(obj[k]))) return false;
  if (!keys.some((k) => typeof obj[k] === "number" && Number.isFinite(obj[k]))) {
    return false;
  }

  const exactAgg = keys.filter(
    (k) =>
      (AGGREGATE_VALUE_KEYS as readonly string[]).includes(k) ||
      /^(sum|total|avg|average|mean|count)_/i.test(k) ||
      /_(sum|total|amount|avg|count)$/i.test(k),
  );
  // Classic aggregate envelope: mostly total/sum/count-style keys.
  if (exactAgg.length >= 1 && exactAgg.length >= keys.length - 1) return true;
  if (exactAgg.length >= 2) return true;
  // Lone numeric scalar object, e.g. { amount: 42 }.
  if (keys.length === 1 && typeof obj[keys[0]] === "number") return true;
  return false;
}

function aggregateHeadline(
  obj: Record<string, unknown>,
  title = "",
): MetricSurface | null {
  const preferred = [
    "total",
    "sum",
    "sum_amount",
    "total_amount",
    "amount",
    "value",
    "avg",
    "average",
    "mean",
  ];
  let hit: { key: string; value: number } | null = null;
  for (const key of preferred) {
    const v = obj[key];
    if (typeof v === "number" && Number.isFinite(v)) {
      hit = { key, value: v };
      break;
    }
  }
  if (!hit) {
    for (const [key, v] of Object.entries(obj)) {
      if (typeof v !== "number" || !Number.isFinite(v)) continue;
      if (/count|min|max/i.test(key)) continue;
      hit = { key, value: v };
      break;
    }
  }
  if (!hit) {
    for (const [key, v] of Object.entries(obj)) {
      if (typeof v === "number" && Number.isFinite(v)) {
        hit = { key, value: v };
        break;
      }
    }
  }
  if (!hit) return null;

  const headline = formatMetricNumber(hit.value, {
    key: hit.key,
    title,
  });
  let subtitle = humanizeFieldLabel(hit.key);
  if (typeof obj.count === "number" && Number.isFinite(obj.count)) {
    const n = Math.trunc(obj.count);
    subtitle = n === 1 ? "1 item" : `${n} items`;
  }
  return { kind: "metric", headline, subtitle };
}

/** Single-number / aggregate object → editorial headline metric. */
export function asMetricSurface(
  content: unknown,
  box?: BoxNode,
): MetricSurface | null {
  const title = box?.name || "";
  if (typeof content === "number" && Number.isFinite(content)) {
    return {
      kind: "metric",
      headline: formatMetricNumber(content, { title }),
      subtitle: title ? humanizeBoxTitle(title) : "Total",
    };
  }
  if (isPlainObject(content) && isAggregateObject(content)) {
    return aggregateHeadline(content, title);
  }
  if (Array.isArray(content) && content.length === 1 && isPlainObject(content[0])) {
    const row = content[0] as Record<string, unknown>;
    if (isAggregateObject(row)) return aggregateHeadline(row, title);
  }
  return null;
}

/** Detect label + amount columns on sample rows (any count, including schema probes). */
function listTotalSchema(
  objects: Record<string, unknown>[],
  opts: { forced?: boolean } = {},
): { amountKey: string; hasDue: boolean } | null {
  if (!objects.length) return null;
  if (!opts.forced) {
    if (objects.some(looksLikeAllocationRow)) return null;
    if (objects.every(looksLikeHourRow)) return null;
  }

  let amountKey: string | null = null;
  let labeled = 0;
  let numbered = 0;
  let hasDue = false;
  for (const r of objects) {
    if (pickStringField(r, LABEL_KEYS)) labeled++;
    if ("days_until" in r || "due" in r) hasDue = true;
    let amt = pickNumberField(r, MONEY_AMOUNT_KEYS);
    if (!amt && opts.forced) {
      // Forced: first numeric column that isn't an obvious timing field.
      for (const [key, v] of Object.entries(r)) {
        if (typeof v === "number" && Number.isFinite(v) && !/day|due|hour/i.test(key)) {
          amt = { key, value: v };
          break;
        }
      }
    }
    if (amt) {
      numbered++;
      if (!amountKey) amountKey = amt.key;
    }
  }
  if (!amountKey) return null;
  const need = opts.forced ? 1 : Math.ceil(objects.length * 0.6);
  if (labeled < need) return null;
  if (numbered < need) return null;
  return { amountKey, hasDue };
}

function listTotalCountLabel(n: number, dueish: boolean): string {
  if (dueish) return n === 1 ? "1 due" : `${n} due`;
  return n === 1 ? "1 item" : `${n} items`;
}

function emptyListTotalSurface(
  box: BoxNode | undefined,
  amountKey: string,
  dueish: boolean,
): ListTotalSurface {
  const title = box?.name || "";
  return {
    kind: "list_total",
    total: formatMetricNumber(0, { money: true, title, key: amountKey }),
    countLabel: listTotalCountLabel(0, dueish),
    rows: [],
    totalRows: 0,
  };
}

/** Immediate upstream row tables used to keep empty filters shaped as list_total. */
function upstreamListTotalSchema(
  box: BoxNode,
  allBoxes: BoxNode[],
  edges: Edge[],
  pubs: Publication[],
  opts: { forced?: boolean } = {},
): { amountKey: string; hasDue: boolean } | null {
  const inbound = edges.filter((e) => e.dst_box_id === box.id);
  for (const edge of inbound) {
    const src = allBoxes.find((b) => b.id === edge.src_box_id);
    if (!src) continue;
    const content = primaryContent(src, pubs);
    if (!Array.isArray(content) || !content.length) continue;
    const objects = content.filter(isPlainObject) as Record<string, unknown>[];
    if (objects.length !== content.length) continue;
    const schema = listTotalSchema(objects, opts);
    if (schema) return schema;
  }
  return null;
}

/**
 * Bills / spend rows with a label + money column → headline total + list.
 * Column-shaped for any row count (0/1/N). Empty filters borrow upstream schema
 * so the card stays list_total ($0.00 · 0 items/due) day to day.
 */
export function arrayAsListTotal(
  rows: unknown[],
  box?: BoxNode,
  opts: { forced?: boolean } = {},
  allBoxes: BoxNode[] = [],
  edges: Edge[] = [],
  pubs: Publication[] = [],
): ListTotalSurface | null {
  const title = box?.name || "";
  const titleDueish = /due|bill|invoice|payment/i.test(title);

  if (!rows.length) {
    const upstream =
      box && (allBoxes.length || edges.length)
        ? upstreamListTotalSchema(box, allBoxes, edges, pubs, opts)
        : null;
    if (upstream) {
      return emptyListTotalSurface(
        box,
        upstream.amountKey,
        titleDueish || upstream.hasDue,
      );
    }
    if (opts.forced) {
      return emptyListTotalSurface(box, "amount", titleDueish);
    }
    return null;
  }

  const objects = rows.filter(isPlainObject) as Record<string, unknown>[];
  if (objects.length !== rows.length) return null;
  if (!opts.forced && arrayAsTargetMark(objects, box)) return null;

  const schema = listTotalSchema(objects, opts);
  if (!schema) return null;

  const dueish = titleDueish || schema.hasDue;
  let sum = 0;
  const listRows = objects.map((r) => {
    const label = pickStringField(r, LABEL_KEYS) || "Item";
    const amt = pickNumberField(r, MONEY_AMOUNT_KEYS);
    const value = amt?.value ?? 0;
    sum += value;
    const due = dueCue(r);
    return {
      label,
      amount: formatMetricNumber(value, {
        money: true,
        key: schema.amountKey,
        title,
      }),
      cue: due?.cue,
      cueTone: due?.cueTone,
    };
  });

  const n = listRows.length;
  return {
    kind: "list_total",
    total: formatMetricNumber(sum, {
      money: true,
      title,
      key: schema.amountKey,
    }),
    countLabel: listTotalCountLabel(n, dueish),
    rows: listRows.slice(0, 5),
    totalRows: n,
  };
}

function positionalTargetFields(row: Record<string, unknown>): {
  label: string;
  value: number;
  valueKey: string;
  target: number;
  targetKey: string;
} | null {
  let label: string | null = pickStringField(row, LABEL_KEYS);
  let labelKey = "";
  const numeric: { key: string; value: number }[] = [];
  for (const [key, v] of Object.entries(row)) {
    if (typeof v === "string" && v.trim() && !label) {
      label = v.trim();
      labelKey = key;
      continue;
    }
    if (typeof v === "number" && Number.isFinite(v)) {
      numeric.push({ key, value: v });
    }
  }
  if (!label) {
    // Fall back to a readable key if somehow only numbers exist.
    label = labelKey || "Item";
  }
  if (numeric.length < 2) return null;
  return {
    label,
    value: numeric[0].value,
    valueKey: numeric[0].key,
    target: numeric[1].value,
    targetKey: numeric[1].key,
  };
}

/** Value vs target / budget / threshold → target-mark gauge rows. */
export function arrayAsTargetMark(
  rows: unknown[],
  box?: BoxNode,
  opts: { forced?: boolean } = {},
): TargetMarkSurface | null {
  if (!rows.length) return null;
  const objects = rows.filter(isPlainObject) as Record<string, unknown>[];
  if (objects.length !== rows.length) return null;
  if (!opts.forced) {
    if (objects.some(looksLikeAllocationRow)) return null;
    if (objects.every(looksLikeHourRow)) return null;
  }

  let matched = 0;
  const parsed: {
    label: string;
    value: number;
    valueKey: string;
    target: number;
    targetKey: string;
  }[] = [];

  for (const r of objects) {
    const label = pickStringField(r, LABEL_KEYS);
    const value = pickNumberField(r, TARGET_VALUE_KEYS);
    const target = pickNumberField(r, TARGET_LIMIT_KEYS);
    if (label && value && target && value.key !== target.key) {
      matched++;
      parsed.push({
        label,
        value: value.value,
        valueKey: value.key,
        target: target.value,
        targetKey: target.key,
      });
      continue;
    }
    if (opts.forced) {
      const positional = positionalTargetFields(r);
      if (positional) {
        matched++;
        parsed.push(positional);
      }
    }
  }
  const need = opts.forced ? 1 : Math.ceil(objects.length * 0.6);
  if (matched < need) return null;
  if (!parsed.length) return null;

  const title = box?.name || "";
  let okCount = 0;
  const items = parsed.map((p) => {
    const ok = p.value <= p.target;
    if (ok) okCount++;
    const scale = Math.max(p.value, p.target, 0) * 1.2 || 1;
    const money =
      MONEY_HINT.test(p.valueKey) ||
      MONEY_HINT.test(p.targetKey) ||
      MONEY_HINT.test(title) ||
      MONEY_HINT.test(p.label);
    return {
      label: p.label,
      valueLabel: formatMetricNumber(p.value, {
        money,
        key: p.valueKey,
        title,
      }),
      targetLabel: `target ${formatMetricNumber(p.target, {
        money,
        key: p.targetKey,
        title,
      })}`,
      ok,
      valueRatio: Math.min(1, Math.max(0, p.value / scale)),
      targetRatio: Math.min(1, Math.max(0, p.target / scale)),
    };
  });

  const n = items.length;
  const summary =
    okCount === n
      ? n === 1
        ? "At or below target"
        : `All ${n} at or below target`
      : okCount === 0
        ? n === 1
          ? "Above target"
          : `0 of ${n} at or below target`
        : `${okCount} of ${n} at or below target`;

  return {
    kind: "target_mark",
    summary,
    items: items.slice(0, 5),
    totalItems: n,
  };
}

/**
 * Targeted hour OK / Not OK slots.
 * Uses explicit status fields and/or a small upstream hour set (1–6 hours).
 * Full daytime comfort windows (upstream > 6 hours) stay on hour_strip.
 */
export function arrayAsHourStatus(
  rows: unknown[],
  box?: BoxNode,
  allBoxes: BoxNode[] = [],
  edges: Edge[] = [],
  pubs: Publication[] = [],
  opts: { forced?: boolean } = {},
): HourStatusSurface | null {
  if (!rows.length && !edges.length) return null;
  const objects = rows.filter(isPlainObject) as Record<string, unknown>[];
  if (rows.length && objects.length !== rows.length) return null;

  const currentByHour = new Map<string, Record<string, unknown>>();
  for (const r of objects) {
    const label = parseHourLabel(r.hour);
    if (!label) {
      // Not an hour table — only continue if we can still use upstream alone.
      if (objects.length) return null;
      break;
    }
    currentByHour.set(label, r);
  }

  const hasStatus = [...currentByHour.values()].some(
    (r) => rowHourStatus(r) != null,
  );
  const upstream = box
    ? upstreamHourSources(box, allBoxes, edges, pubs)
    : [];
  const targetedUpstream = upstream.find(
    (u) => u.hours.length >= 1 && u.hours.length <= 6,
  );
  const broadUpstream = upstream.find((u) => u.hours.length > 6);

  // Full daytime strip path: broad upstream hour source and no explicit status.
  if (!opts.forced && broadUpstream && !hasStatus && !targetedUpstream) {
    return null;
  }

  if (!opts.forced && !hasStatus && !targetedUpstream) return null;

  // Forced mode: current hour rows alone are enough (cap at 6 slots).
  if (opts.forced && !hasStatus && !targetedUpstream && !currentByHour.size) {
    return null;
  }

  let targetHours = targetedUpstream
    ? [...targetedUpstream.hours]
    : [...currentByHour.keys()].sort((a, b) => hourToIndex(a) - hourToIndex(b));

  if (!targetHours.length) return null;
  if (!opts.forced && targetHours.length > 6) return null;
  if (opts.forced && targetHours.length > 6) {
    // Keep a focused slot set even if the agent forced hour_status on a dense feed.
    targetHours = targetHours.slice(0, 6);
  }

  // Prefer metrics from upstream rows when the filtered box only keeps passers.
  const upstreamByHour = new Map<string, Record<string, unknown>>();
  if (targetedUpstream) {
    for (const r of targetedUpstream.rows) {
      const label = parseHourLabel(r.hour);
      if (label) upstreamByHour.set(label, r);
    }
  }

  const hours = targetHours.map((hour) => {
    const current = currentByHour.get(hour);
    const upstreamRow = upstreamByHour.get(hour);
    let ok = false;
    if (hasStatus && current) {
      ok = rowHourStatus(current) === true;
    } else if (hasStatus && !current) {
      ok = false;
    } else {
      // Presence in the filtered box means OK when no status field exists.
      ok = !!current;
    }
    const hoverRow = current || upstreamRow;
    return {
      hour,
      ok,
      hover: hoverRow ? hourHoverPill(hoverRow) : undefined,
    };
  });

  const okCount = hours.filter((h) => h.ok).length;
  const n = hours.length;
  const summary =
    okCount === n
      ? n === 1
        ? "1 hour OK"
        : `All ${n} hours OK`
      : okCount === 0
        ? `0 of ${n} hours OK`
        : `${okCount} of ${n} hours OK`;

  return { kind: "hour_status", summary, hours };
}

/** Daytime hour strip for comfort-window style selections (07:00–20:00). */
export function arrayAsHourStrip(
  rows: unknown[],
  box?: BoxNode,
  allBoxes: BoxNode[] = [],
  edges: Edge[] = [],
  pubs: Publication[] = [],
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

  // Targeted hour checks (small upstream set or explicit status) use hour_status.
  if (box && (allBoxes.length || edges.length)) {
    const status = arrayAsHourStatus(rows, box, allBoxes, edges, pubs);
    if (status) return null;
  }

  const first = unique[0];
  const last = unique[unique.length - 1];
  const n = unique.length;
  const windowLabel = first === last ? first : `${first} – ${last}`;
  return {
    kind: "hour_strip",
    lit: unique,
    windowLabel,
    summary: hourCountLabel(n, box?.name || ""),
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

function inferArraySurface(
  content: unknown[],
  box: BoxNode,
  pubs: Publication[],
  allBoxes: BoxNode[],
  edges: Edge[],
): SurfaceCore | null {
  const hourStatus = arrayAsHourStatus(content, box, allBoxes, edges, pubs);
  if (hourStatus) return hourStatus;
  const strip = arrayAsHourStrip(content, box, allBoxes, edges, pubs);
  if (strip) return strip;
  const allocation = arrayAsAllocation(content);
  if (allocation) return allocation;
  const targetMark = arrayAsTargetMark(content, box);
  if (targetMark) return targetMark;
  const series = arrayAsSeries(content);
  if (series) return series;
  const listTotal = arrayAsListTotal(content, box, {}, allBoxes, edges, pubs);
  if (listTotal) return listTotal;
  const metric = asMetricSurface(content, box);
  if (metric) return metric;
  const bars = arrayAsBars(content);
  if (bars) return bars;
  const links = arrayAsLinks(content);
  if (links) return links;
  const gauges = arrayAsGauges(content);
  if (gauges) return enrichStationLabels(gauges, box, allBoxes);
  const table = arrayAsTable(content);
  if (table) return table;
  return null;
}

function firstArrayPayload(content: unknown): unknown[] | null {
  if (Array.isArray(content)) return content;
  if (isPlainObject(content)) {
    for (const v of Object.values(content)) {
      if (Array.isArray(v) && v.length) return v;
    }
  }
  return null;
}

function forcedMetricFromRows(rows: unknown[], box: BoxNode): MetricSurface | null {
  const objects = rows.filter(isPlainObject) as Record<string, unknown>[];
  if (!objects.length || objects.length !== rows.length) return null;
  const amountKey =
    pickNumberField(objects[0], MONEY_AMOUNT_KEYS)?.key ||
    Object.keys(objects[0]).find((k) => typeof objects[0][k] === "number");
  if (!amountKey) return null;
  let sum = 0;
  let n = 0;
  for (const r of objects) {
    const v = r[amountKey];
    if (typeof v === "number" && Number.isFinite(v)) {
      sum += v;
      n += 1;
    }
  }
  if (!n) return null;
  return {
    kind: "metric",
    headline: formatMetricNumber(sum, {
      key: amountKey,
      title: box.name || "",
    }),
    subtitle: n === 1 ? "1 item" : `${n} items`,
  };
}

/**
 * Honor an explicit config.display mode when the payload can render it.
 * Returns null when the mode is auto or the data cannot support the mode.
 */
export function surfaceFromDisplayMode(
  mode: DisplayMode,
  content: unknown,
  box: BoxNode,
  pubs: Publication[],
  allBoxes: BoxNode[],
  edges: Edge[],
): SurfaceCore | null {
  if (mode === "auto") return null;

  const rows = firstArrayPayload(content);

  switch (mode) {
    case "metric": {
      const direct = asMetricSurface(content, box);
      if (direct) return direct;
      if (rows) return forcedMetricFromRows(rows, box);
      return null;
    }
    case "list_total":
      return rows
        ? arrayAsListTotal(rows, box, { forced: true }, allBoxes, edges, pubs)
        : arrayAsListTotal([], box, { forced: true }, allBoxes, edges, pubs);
    case "hour_status":
      return rows
        ? arrayAsHourStatus(rows, box, allBoxes, edges, pubs, { forced: true })
        : null;
    case "target_gauge":
      return rows ? arrayAsTargetMark(rows, box, { forced: true }) : null;
    case "allocation":
      return rows ? arrayAsAllocation(rows) : null;
    case "sparkline":
      return rows ? arrayAsSeries(rows, { forced: true }) : null;
    case "prose":
      return asProse(content, box, { forced: true });
    case "table": {
      if (rows) return arrayAsTable(rows);
      if (isPlainObject(content)) return stringMapAsTable(content);
      return null;
    }
    default:
      return null;
  }
}

function inferSurface(
  content: unknown,
  box: BoxNode,
  pubs: Publication[],
  allBoxes: BoxNode[],
  edges: Edge[],
): SurfaceCore {
  const prose = asProse(content, box);
  if (prose) return prose;

  if (Array.isArray(content)) {
    const inferred = inferArraySurface(content, box, pubs, allBoxes, edges);
    if (inferred) return inferred;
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
    const metricObj = asMetricSurface(content, box);
    if (metricObj) return metricObj;

    const asTable = stringMapAsTable(content);
    if (asTable) return asTable;

    for (const v of Object.values(content)) {
      if (Array.isArray(v) && v.length) {
        const inferred = inferArraySurface(v, box, pubs, allBoxes, edges);
        if (inferred) return inferred;
      }
      if (isPlainObject(v)) {
        const nestedMetric = asMetricSurface(v, box);
        if (nestedMetric) return nestedMetric;
        const nested = stringMapAsTable(v);
        if (nested) return nested;
      }
    }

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

  if (typeof content === "number" || typeof content === "boolean") {
    const metric = asMetricSurface(content, box);
    if (metric) return metric;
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

/** Visual surface for a box card — never blank when data exists. */
export function boxSurface(
  box: BoxNode,
  pubs: Publication[],
  allBoxes: BoxNode[] = [],
  edges: Edge[] = [],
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

  const mode = displayModeOf(box);
  if (mode !== "auto") {
    const forced = surfaceFromDisplayMode(
      mode,
      content,
      box,
      pubs,
      allBoxes,
      edges,
    );
    if (forced) return forced;
    // Explicit mode that cannot render: quiet mismatch note above fallback.
    const fallback = inferSurface(content, box, pubs, allBoxes, edges);
    return withDisplayNote(fallback, displayMismatchNote(mode));
  }

  return inferSurface(content, box, pubs, allBoxes, edges);
}

/** Compact cue when intermediary is zoomed out. */
export function compactCue(box: BoxNode, pubs: Publication[], surface: BoxSurface): string {
  const reading = primaryReading(box, pubs);
  if (reading) return reading.value;
  if (surface.kind === "gauges" && surface.items[0]) return surface.items[0].value;
  if (surface.kind === "series") return surface.current;
  if (surface.kind === "hour_strip") return `${surface.windowLabel} · ${surface.summary}`;
  if (surface.kind === "hour_status") return surface.summary;
  if (surface.kind === "allocation") return surface.totalLabel;
  if (surface.kind === "metric") return surface.headline;
  if (surface.kind === "list_total") return `${surface.total} · ${surface.countLabel}`;
  if (surface.kind === "target_mark") return surface.summary;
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
