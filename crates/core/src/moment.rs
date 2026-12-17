//! A clock and a transaction are independent. Use the caller's read transaction for both.
use crate::{
    error::{CoreError, CoreResult},
    history,
};
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

fn invalid() -> CoreError {
    CoreError::Validation(
        "That time is outside the selected change. Pick a time on the clock.".into(),
    )
}
fn utc(s: &str) -> CoreResult<i64> {
    if !s.ends_with('Z')
        || s.len() > 27
        || !s.contains('T')
        || s.split_once('.')
            .is_some_and(|(_, tail)| !(2..=7).contains(&tail.len()))
    {
        return Err(invalid());
    }
    Ok(DateTime::parse_from_rfc3339(s)
        .map_err(|_| invalid())?
        .timestamp_micros())
}
fn stamp(us: i64) -> CoreResult<String> {
    Ok(DateTime::<Utc>::from_timestamp_micros(us)
        .ok_or_else(invalid)?
        .to_rfc3339_opts(SecondsFormat::AutoSi, true))
}
pub fn resolve(
    c: &Connection,
    p: &str,
    at: Option<&str>,
    clock: Option<&str>,
) -> CoreResult<Value> {
    let now = Utc::now().timestamp_micros();
    let spec = at.unwrap_or("main");
    let timed = spec.contains('T') && spec.contains(':');
    let expanded = spec
        .strip_prefix("b1.")
        .filter(|n| n.parse::<u64>().is_ok())
        .map(|n| format!("main@{n}"));
    let state = expanded.as_deref().unwrap_or(spec);
    if clock.is_some() && !state.contains('@') {
        return Err(invalid());
    }
    let given = if timed {
        Some(utc(spec)?)
    } else {
        clock.map(utc).transpose()?
    };
    let (b, n, ms) = history::resolve(c, p, Some(state)).map_err(|e| {
        if timed || state.contains('@') {
            invalid()
        } else {
            e
        }
    })?;
    let recorded = ms * 1000;
    let saved = if given.is_none() && !state.contains('@') {
        c.query_row(
            "SELECT instant FROM history_moments WHERE project_id=? AND name=? AND kind='commits'",
            params![p, spec],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    } else {
        None
    };
    let time = given.or(saved).unwrap_or_else(|| {
        if at.is_none() || state == "main" {
            // A new marker can itself write the next transaction in this millisecond.
            // Issue live pairs at the same precision as the journal. An explicit
            // microsecond inside a closed interval still round-trips unchanged.
            now.div_euclid(1000).saturating_mul(1000).max(recorded)
        } else {
            recorded
        }
    });
    let next=c.query_row("SELECT recorded_at_ms FROM history_ticks WHERE project_id=? AND seq>? ORDER BY seq LIMIT 1",params![p,n],|r|r.get::<_,i64>(0)).optional()?.map(|v|v*1000).unwrap_or(now.max(recorded));
    if time < recorded || time > next {
        return Err(invalid());
    }
    let cursor = format!("{b}@{n}");
    Ok(
        json!({"at":if b=="main"{format!("b1.{n}")}else{cursor.clone()},"cursor":cursor,"time":stamp(time)?,"recorded_at":stamp(recorded)?,"recorded_at_ms":ms,"time_ms":time/1000,"seq":n,"branch":b}),
    )
}
pub fn graph(c: &Connection, p: &str, at: Option<&str>, clock: Option<&str>) -> CoreResult<Value> {
    let loc = resolve(c, p, at, clock)?;
    let mut g = history::graph(c, p, loc["cursor"].as_str())?;
    let zone = g["boxes"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|b| b["config"]["calendar"]["zone"].as_str())
        .unwrap_or("UTC")
        .to_owned();
    g["zone"] = json!(zone);
    g.as_object_mut()
        .unwrap()
        .extend(loc.as_object().unwrap().clone());
    Ok(g)
}

#[test]
fn live_marker_survives_a_tick_in_its_own_millisecond() {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(
        "CREATE TABLE history_ticks(project_id TEXT,seq INTEGER,recorded_at_ms INTEGER);
    CREATE TABLE history_branches(project_id TEXT,name TEXT,created_seq INTEGER);
    CREATE TABLE history_commits(project_id TEXT,name TEXT,cursor TEXT);
    CREATE TABLE history_moments(project_id TEXT,name TEXT,kind TEXT,instant INTEGER);
    INSERT INTO history_branches VALUES('p','main',1);
    INSERT INTO history_ticks VALUES('p',1,1000);",
    )
    .unwrap();
    let current = resolve(&c, "p", Some("main"), None).unwrap();
    let when = current["time"].as_str().unwrap();
    let n = utc(when).unwrap();
    assert_eq!(n % 1000, 0);
    c.execute("INSERT INTO history_ticks VALUES('p',2,?)", [n / 1000])
        .unwrap();
    c.execute(
        "INSERT INTO history_commits VALUES('p','outage','main@1')",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO history_moments VALUES('p','outage','commits',?)",
        [n],
    )
    .unwrap();
    assert_eq!(resolve(&c, "p", Some("outage"), None).unwrap(), current);
    assert_eq!(resolve(&c, "p", Some("b1.1"), Some(when)).unwrap(), current);
    let exact = "1970-01-01T00:00:01.000009Z";
    assert_eq!(
        resolve(&c, "p", Some("b1.1"), Some(exact)).unwrap()["time"],
        exact
    );
    assert!(resolve(&c, "p", Some("b1.1"), Some("1970-01-01T00:00:01.0000001Z")).is_err());
    assert!(resolve(&c, "p", Some("b1.1"), Some(&stamp(n + 1).unwrap())).is_err());
}
