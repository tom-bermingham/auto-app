import type { BoxHistoryEntry } from "../api/types";
import { makeSessionHistoryEntry } from "./display";

/** Last observed primary value per box (for change detection). */
const lastSeen = new Map<string, unknown>();
/** In-session snapshot trail per box (newest first). */
const trails = new Map<string, BoxHistoryEntry[]>();

function valuesEqual(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  try {
    return JSON.stringify(a) === JSON.stringify(b);
  } catch {
    return false;
  }
}

/**
 * Record the live value for a box so reactive recomputes keep an inspectable
 * snapshot trail even when the backend /history endpoint has not yet written
 * a separate entry.
 */
export function trackBoxHistoryValue(
  boxId: string,
  value: unknown,
  opts?: { status?: string; timestamp?: number },
): void {
  if (!boxId) return;
  const prev = lastSeen.get(boxId);
  const hasPrev = lastSeen.has(boxId);
  lastSeen.set(boxId, value);

  if (value == null) return;

  const trail = trails.get(boxId) ?? [];
  const stamp = opts?.timestamp ?? Date.now();
  const status = opts?.status || "succeeded";

  if (!hasPrev) {
    trail.unshift(makeSessionHistoryEntry(value, { status, timestamp: stamp }));
    trails.set(boxId, trail.slice(0, 25));
    return;
  }

  if (valuesEqual(prev, value)) return;

  if (!trail.length || !valuesEqual(trail[0]?.value, value)) {
    trail.unshift(makeSessionHistoryEntry(value, { status, timestamp: stamp }));
    trails.set(boxId, trail.slice(0, 25));
  }
}

/** Newest-first in-session snapshots for a box. */
export function getSessionBoxHistory(boxId: string): BoxHistoryEntry[] {
  return trails.get(boxId)?.slice() ?? [];
}

/** Test helper — clear all session trails. */
export function clearSessionBoxHistory(boxId?: string): void {
  if (boxId) {
    trails.delete(boxId);
    lastSeen.delete(boxId);
    return;
  }
  trails.clear();
  lastSeen.clear();
}
