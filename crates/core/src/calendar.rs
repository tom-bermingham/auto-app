use crate::{
    db::queries,
    error::{CoreError, CoreResult},
    model::{MisfirePolicy, TimerSchedule},
    timer::{next_tick_after, DueTickPlan},
};
use chrono::{DateTime, Datelike, Days, LocalResult, NaiveTime, TimeZone};
use chrono_tz::Tz;
use rusqlite::Connection;
use serde_json::Value;

pub struct Calendar {
    tz: Tz,
    days: Vec<u64>,
    time: NaiveTime,
    later: bool,
}
fn invalid() -> CoreError {
    CoreError::Validation("Calendar requires an IANA zone, ISO weekdays 1–7 and HH:MM:SS".into())
}
pub fn parse(config: &Value) -> CoreResult<Option<Calendar>> {
    let mut c = &config["calendar"];
    if c.is_null() {
        if config["kind"] == "calendar" {
            c = config
        } else {
            return Ok(None);
        }
    }
    let tz = c["zone"]
        .as_str()
        .or(c["timezone"].as_str())
        .ok_or_else(invalid)?
        .parse()
        .map_err(|_| invalid())?;
    let time = c["time"]
        .as_str()
        .or(c["local_time"].as_str())
        .ok_or_else(invalid)?;
    let time = NaiveTime::parse_from_str(time, "%H:%M:%S")
        .or_else(|_| NaiveTime::parse_from_str(time, "%H:%M"))
        .map_err(|_| invalid())?;
    let days = c["weekdays"]
        .as_array()
        .ok_or_else(invalid)?
        .iter()
        .map(|v| {
            v.as_u64()
                .filter(|x| (1..=7).contains(x))
                .ok_or_else(invalid)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if days.is_empty()
        || !matches!(c["fold"].as_str(), None | Some("earlier" | "later"))
        || (!c["gap"].is_null() && c["gap"] != "skip")
    {
        return Err(invalid());
    }
    Ok(Some(Calendar {
        tz,
        time,
        days,
        later: c["fold"] == "later",
    }))
}
impl Calendar {
    pub fn after(&self, ms: i64) -> CoreResult<i64> {
        let date = DateTime::from_timestamp_millis(ms)
            .ok_or_else(invalid)?
            .with_timezone(&self.tz)
            .date_naive();
        for d in 0..=16 {
            let next = date.checked_add_days(Days::new(d)).ok_or_else(invalid)?;
            if self
                .days
                .contains(&(next.weekday().number_from_monday() as u64))
            {
                let at = match self.tz.from_local_datetime(&next.and_time(self.time)) {
                    LocalResult::None => continue,
                    LocalResult::Single(x) => x,
                    LocalResult::Ambiguous(a, b) => {
                        if self.later {
                            b
                        } else {
                            a
                        }
                    }
                };
                if at.timestamp_millis() > ms {
                    return Ok(at.timestamp_millis());
                }
            }
        }
        Err(invalid())
    }
}
pub fn next(cfg: &Value, t: &TimerSchedule, at: i64) -> CoreResult<i64> {
    match parse(cfg)? {
        Some(c) => c.after(at),
        None => Ok(next_tick_after(
            t.anchor_utc_ms,
            t.offset_ms,
            t.interval_ms,
            at,
        )),
    }
}
pub fn plan(c: &Connection, t: &TimerSchedule, now: i64) -> CoreResult<DueTickPlan> {
    let b = queries::get_box(c, &t.box_id)?.ok_or_else(invalid)?;
    let cal = parse(&b.config)?;
    let mut st=c.prepare("SELECT instant FROM exceptions WHERE box_id=?1 AND version=?2 AND instant BETWEEN ?3 AND ?4")?;
    let skip = st
        .query_map(
            rusqlite::params![t.box_id, t.schedule_version, t.next_due_ms, now],
            |r| r.get::<_, i64>(0),
        )?
        .collect::<Result<std::collections::HashSet<_>, _>>()?;
    let mut cursor = t.next_due_ms;
    let mut pending = std::collections::VecDeque::new();
    let cap = if matches!(t.misfire_policy, MisfirePolicy::BoundedReplay) {
        t.max_replay.clamp(1, 100) as usize
    } else {
        1
    };
    let mut count = 0;
    if cal.is_none() && cursor <= now {
        // Advance arithmetically over long intervals. Keep enough ticks to replace every possible exception.
        let n = ((now as i128 - cursor as i128) / t.interval_ms as i128 + 1
            - (cap + skip.len()) as i128)
            .max(0) as i64;
        cursor = (cursor as i128 + n as i128 * t.interval_ms as i128) as i64;
        count = n - skip.iter().filter(|k| **k < cursor).count() as i64;
    }
    while cursor <= now {
        if !skip.contains(&cursor) {
            count += 1;
            pending.push_back(cursor);
            if pending.len() > cap {
                pending.pop_front();
            }
        }
        let due = match &cal {
            Some(cal) => cal.after(cursor)?,
            None => cursor.checked_add(t.interval_ms).ok_or_else(invalid)?,
        };
        if due <= cursor {
            return Err(invalid());
        }
        cursor = due;
    }
    if matches!(t.misfire_policy, MisfirePolicy::Skip)
        && pending.back().is_some_and(|x| now - x > 1000)
    {
        pending.clear()
    }
    let skipped = count - pending.len() as i64;
    Ok(DueTickPlan {
        fire_instants: pending
            .into_iter()
            .enumerate()
            .map(|(i, x)| (x, if i == 0 { skipped } else { 0 }))
            .collect(),
        new_next_due_ms: cursor,
        skipped_count: skipped,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dst() {
        let ms = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis();
        let test = |t: &str, f: &str, a: &str| {
            parse(&serde_json::json!({"calendar":{"zone":"America/New_York","weekdays":[7],"time":t,"fold":f}})).unwrap().unwrap().after(ms(a)).unwrap()
        };
        assert_eq!(
            test("02:30", "earlier", "2026-03-08T05:00:00Z"),
            ms("2026-03-15T06:30:00Z")
        );
        assert_eq!(
            test("01:30", "later", "2026-11-01T04:00:00Z"),
            ms("2026-11-01T06:30:00Z")
        );
        assert_eq!(
            test("01:30", "earlier", "2026-11-01T04:00:00Z"),
            ms("2026-11-01T05:30:00Z")
        );
    }
}
