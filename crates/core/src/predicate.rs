//! A restricted expression grammar. Type-check before running the actual jaq filter.
use crate::error::{CoreError, CoreResult as R};
use chrono::{NaiveDate, TimeZone};
use jaq_core::{
    load::{Arena, File, Loader},
    Compiler, Ctx, Filter, Native, RcIter,
};
use jaq_json::Val;
use serde_json::{json, Value as V};
fn err() -> CoreError {
    CoreError::Validation(
        "Use a field, scalar value, comparison, and/or or parentheses in this view.".into(),
    )
}
enum Expr {
    Lit(V),
    Path(usize, Vec<String>),
    Compare(String, Box<Expr>, Box<Expr>),
}
impl Expr {
    fn read(&self, vars: &[V; 4]) -> R<V> {
        match self {
            Self::Lit(v) => Ok(v.clone()),
            Self::Path(k, path) => {
                let mut v = &vars[*k];
                for name in path {
                    v = v
                        .get(name)
                        .ok_or_else(|| CoreError::Validation(format!("Missing field {name}")))?
                }
                if v.is_array() || v.is_object() {
                    return Err(err());
                }
                Ok(v.clone())
            }
            Self::Compare(op, a, b) => {
                let (l, r) = (a.read(vars)?, b.read(vars)?);
                let valid = match op.as_str() {
                    "and" | "or" => l.is_boolean() && r.is_boolean(),
                    "==" | "!=" if l.is_null() || r.is_null() => true,
                    "==" | "!=" if l.is_boolean() => r.is_boolean(),
                    _ => l.is_number() && r.is_number() || l.is_string() && r.is_string(),
                };
                if !valid {
                    return Err(CoreError::Validation(
                        "The selected fields have incompatible types or a missing date.".into(),
                    ));
                }
                Ok(json!(true))
            }
        }
    }
}
struct Parse<'a> {
    s: &'a str,
    n: usize,
    refs: Vec<String>,
}
impl Parse<'_> {
    fn eat(&mut self, t: &str) -> bool {
        self.s = self.s.trim_start();
        if let Some(s) = self.s.strip_prefix(t) {
            self.s = s;
            true
        } else {
            false
        }
    }
    fn expr(&mut self, depth: usize, min: u8) -> R<Expr> {
        self.n += 1;
        if depth > 16 || self.n > 128 {
            return Err(err());
        }
        let mut x = if self.eat("(") {
            let t = self.expr(depth + 1, 0)?;
            if !self.eat(")") {
                return Err(err());
            }
            t
        } else if self.s.starts_with(['.', '$']) {
            let mut k = 0;
            for (j, t) in ["$selection", "$cursor_time", "$days_until"]
                .iter()
                .enumerate()
            {
                if self.eat(t) {
                    k = j + 1;
                    break;
                }
            }
            let mut fields = vec![];
            while self.eat(".") {
                let n = self
                    .s
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count();
                if n == 0 || self.s.as_bytes()[0].is_ascii_digit() || fields.len() >= 16 {
                    return Err(err());
                }
                fields.push(self.s[..n].to_string());
                self.s = &self.s[n..]
            }
            if fields.is_empty() {
                return Err(err());
            }
            if k == 1 {
                self.refs.push(fields[0].clone())
            }
            Expr::Path(k, fields)
        } else {
            if !matches!(
                self.s.as_bytes().first(),
                Some(b'"' | b't' | b'f' | b'n' | b'-' | b'0'..=b'9')
            ) {
                return Err(err());
            }
            let mut d = serde_json::Deserializer::from_str(self.s).into_iter::<V>();
            let v = d.next().ok_or_else(err)?.map_err(|_| err())?;
            if v.is_object() || v.is_array() {
                return Err(err());
            }
            self.s = &self.s[d.byte_offset()..];
            Expr::Lit(v)
        };
        loop {
            self.s = self.s.trim_start();
            let Some((op, prec)) = [
                ("or", 1),
                ("and", 2),
                ("==", 3),
                ("!=", 3),
                ("<=", 3),
                (">=", 3),
                ("<", 3),
                (">", 3),
            ]
            .into_iter()
            .find(|(op, _)| self.s.starts_with(op)) else {
                break;
            };
            if prec < min {
                break;
            }
            self.s = &self.s[op.len()..];
            self.n += 1;
            x = Expr::Compare(
                op.into(),
                Box::new(x),
                Box::new(self.expr(depth + 1, prec + 1)?),
            )
        }
        Ok(x)
    }
}
pub struct Predicate {
    filter: Filter<Native<Val>>,
    ast: Expr,
    pub refs: Vec<String>,
}
impl Predicate {
    pub fn compile(code: &str) -> R<Self> {
        if code.len() > 2048 {
            return Err(err());
        }
        let mut parser = Parse {
            s: code,
            n: 0,
            refs: vec![],
        };
        let ast = parser.expr(1, 0)?;
        if !parser.s.trim().is_empty() {
            return Err(err());
        }
        let loader = Loader::new(jaq_std::defs().chain(jaq_json::defs()));
        let arena = Arena::default();
        let modules = loader
            .load(&arena, File { code, path: () })
            .map_err(|_| err())?;
        let filter = Compiler::default()
            .with_funs(jaq_std::funs().chain(jaq_json::funs()))
            .with_global_vars(["$selection", "$cursor_time", "$days_until"])
            .compile(modules)
            .map_err(|_| err())?;
        Ok(Self {
            filter,
            ast,
            refs: parser.refs,
        })
    }
    pub fn test(&self, vars: &[V; 4]) -> R<bool> {
        self.ast.read(vars)?;
        let input = RcIter::new(std::iter::empty());
        let ctx = Ctx::new(vars[1..].iter().cloned().map(Val::from), &input);
        let mut r = self.filter.run((ctx, Val::from(vars[0].clone())));
        let v = V::from(r.next().ok_or_else(err)?.map_err(|_| err())?);
        if r.next().is_some() {
            return Err(err());
        }
        v.as_bool().ok_or_else(err)
    }
}
pub fn variables(row: &V, sel: &V, zone: &str, at: i64, dates: &[V]) -> R<[V; 4]> {
    let zone: chrono_tz::Tz = zone.parse().map_err(|_| err())?;
    let now = zone.timestamp_millis_opt(at).single().ok_or_else(err)?;
    let mut days = json!({});
    for f in dates {
        let key = f.as_str().ok_or_else(err)?;
        let dt = row[key].as_str().and_then(|s| {
            NaiveDate::parse_from_str(s, "%Y-%m-%d").ok().or_else(|| {
                chrono::DateTime::parse_from_rfc3339(s)
                    .ok()
                    .map(|t| t.with_timezone(&zone).date_naive())
            })
        });
        days[key] = json!(dt.map(|t| (t - now.date_naive()).num_days()));
    }
    Ok([
        row.clone(),
        sel.clone(),
        json!({"date":now.date_naive().to_string(),"zone":zone.name(),"utc":now.to_utc().to_rfc3339_opts(chrono::SecondsFormat::AutoSi,true)}),
        days,
    ])
}
#[test]
fn local_midnight() {
    let row = json!({"date":"2026-12-18","city":"NYC"});
    let f = Predicate::compile("$days_until.date >= 0 and $days_until.date <= 3").unwrap();
    for (date, expected) in [
        ("2026-12-19T04:59:59Z", true),
        ("2026-12-19T05:00:00Z", false),
    ] {
        let vars = variables(
            &row,
            &json!({"region":null}),
            "America/New_York",
            chrono::DateTime::parse_from_rfc3339(date)
                .unwrap()
                .timestamp_millis(),
            &[json!("date")],
        )
        .unwrap();
        assert_eq!(f.test(&vars).unwrap(), expected);
        assert!(
            Predicate::compile("$selection.region == null or .city == $selection.region")
                .unwrap()
                .test(&vars)
                .unwrap()
        );
        assert!(Predicate::compile(".city == 3")
            .unwrap()
            .test(&vars)
            .is_err())
    }
    for bad in [
        "recurse",
        "..",
        "map(.date)",
        ".x | .y",
        "1,2",
        "[.x]",
        "import \"foo\" as x; .",
    ] {
        assert!(Predicate::compile(bad).is_err())
    }
}
