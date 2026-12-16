use crate::model::MisfirePolicy;

/// Exact UTC elapsed-time schedule math:
///   tick(n) = anchor_utc_ms + offset_ms + n * interval_ms
///   interval_ms >= 1000, 0 <= offset_ms < interval_ms
/// Returns the smallest tick strictly greater than `after_ms`.
pub fn next_tick_after(anchor_utc_ms: i64, offset_ms: i64, interval_ms: i64, after_ms: i64) -> i64 {
    let interval = interval_ms.max(1000);
    let offset = offset_ms.rem_euclid(interval);
    let base = i128::from(anchor_utc_ms) + i128::from(offset);
    let elapsed = i128::from(after_ms) - base;
    let interval = i128::from(interval);
    let n = if elapsed < 0 {
        0
    } else {
        elapsed / interval + 1
    };
    (base + n * interval).min(i64::MAX as i128) as i64
}

/// Compute the next `count` scheduled UTC instants strictly after `after_ms`.
pub fn preview_next_ticks(
    anchor_utc_ms: i64,
    offset_ms: i64,
    interval_ms: i64,
    after_ms: i64,
    count: usize,
) -> Vec<i64> {
    let interval = interval_ms.max(1000);
    let first = next_tick_after(anchor_utc_ms, offset_ms, interval, after_ms);
    std::iter::successors(Some(first), |t| t.checked_add(interval))
        .take(count)
        .collect()
}

#[derive(Debug, Clone)]
pub struct DueTickPlan {
    /// Scheduled UTC instants to fire now (each with its missed_count metadata)
    pub fire_instants: Vec<(i64, i64)>, // (scheduled_at_ms, missed_count)
    /// Next due cursor to persist transactionally
    pub new_next_due_ms: i64,
    /// Number of skipped ticks (for audit logging)
    pub skipped_count: i64,
}

/// Given `next_due_ms <= now_ms`, compute which ticks to fire under `misfire_policy`
/// and what the next cursor should advance to.
pub fn plan_due_ticks(
    anchor_utc_ms: i64,
    offset_ms: i64,
    interval_ms: i64,
    next_due_ms: i64,
    now_ms: i64,
    misfire_policy: MisfirePolicy,
    max_replay: i64,
) -> DueTickPlan {
    let interval = interval_ms.max(1000);
    if next_due_ms > now_ms {
        return DueTickPlan {
            fire_instants: Vec::new(),
            new_next_due_ms: next_due_ms,
            skipped_count: 0,
        };
    }

    // A persisted cursor may predate the epoch by more than i64::MAX ms.
    let elapsed = i128::from(now_ms) - i128::from(next_due_ms);
    let total_due = (elapsed / i128::from(interval)) as i64 + 1;
    let instant = |i: i64| (i128::from(next_due_ms) + i128::from(i) * i128::from(interval)) as i64;
    let latest_due = instant(total_due - 1);
    let new_next_due_ms = next_tick_after(anchor_utc_ms, offset_ms, interval, now_ms);

    if total_due == 1 && !matches!(misfire_policy, MisfirePolicy::Skip) {
        return DueTickPlan {
            fire_instants: vec![(next_due_ms, 0)],
            new_next_due_ms,
            skipped_count: 0,
        };
    }

    match misfire_policy {
        MisfirePolicy::Coalesce => DueTickPlan {
            fire_instants: vec![(latest_due, total_due - 1)],
            new_next_due_ms,
            skipped_count: total_due - 1,
        },
        MisfirePolicy::Skip => {
            // Fire only if within 1 second of latest_due, else skip all missed
            let fire = if now_ms - latest_due <= 1000 {
                vec![(latest_due, total_due - 1)]
            } else {
                Vec::new()
            };
            let skipped = total_due - fire.len() as i64;
            DueTickPlan {
                fire_instants: fire,
                new_next_due_ms,
                skipped_count: skipped,
            }
        }
        MisfirePolicy::BoundedReplay => {
            let cap = max_replay.clamp(1, 100).min(total_due);
            let start_idx = total_due - cap;
            let mut fire = Vec::with_capacity(cap as usize);
            for i in start_idx..total_due {
                fire.push((
                    instant(i),
                    if i == start_idx { start_idx } else { 0 },
                ));
            }
            DueTickPlan {
                fire_instants: fire,
                new_next_due_ms,
                skipped_count: start_idx,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use MisfirePolicy::*;

    #[test]
    fn offset_and_misfires_keep_utc_phase() {
        assert_eq!(
            preview_next_ticks(0, 120_000, 900_000, 120_000, 2),
            [1_020_000, 1_920_000]
        );
        assert_eq!(next_tick_after(100, 500, 5000, 599), 600);
        let plan = |policy, now| plan_due_ticks(100, 500, 5000, 600, now, policy, 2);
        let coalesced = plan(Coalesce, 17_200);
        assert_eq!(coalesced.fire_instants, [(15_600, 3)]);
        assert_eq!(coalesced.new_next_due_ms, 20_600);
        assert_eq!(plan(Skip, 17_200).skipped_count, 4);
        assert!(plan(Skip, 2_100).fire_instants.is_empty());
        assert_eq!(plan(Skip, 15_601).fire_instants, [(15_600, 3)]);
        let replay = plan(BoundedReplay, 17_200);
        assert_eq!(replay.fire_instants, [(10_600, 2), (15_600, 0)]);
        assert_eq!(replay.new_next_due_ms, 20_600);
        assert!(plan(Coalesce, 599).fire_instants.is_empty());
        let extreme = plan_due_ticks(0, 0, 1000, i64::MIN, i64::MAX, BoundedReplay, i64::MAX);
        assert_eq!(extreme.fire_instants.len(), 100);
        assert_eq!(extreme.fire_instants.last().unwrap().0, i64::MAX - 615);
    }
}
