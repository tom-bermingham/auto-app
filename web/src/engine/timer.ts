// Match the scheduler's next_tick_after: the first tick is never before
// anchor + offset, and an exact boundary displays the next full interval.
export function secondsUntilTick(
  config: Record<string, unknown> = {},
  now = Date.now(),
) {
  const interval = Math.max(
    1000,
    Number(config.interval_ms ?? Number(config.interval_seconds ?? 900) * 1000),
  );
  const offset = Number(
    config.offset_ms ?? Number(config.offset_seconds ?? 0) * 1000,
  );
  const elapsed = now - Number(config.anchor_utc_ms ?? 0) - offset;
  return Math.ceil(
    (elapsed < 0 ? -elapsed : interval - (elapsed % interval)) / 1000,
  );
}
