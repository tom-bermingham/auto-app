//! Read-only lookups the assistant can make while it answers.
//! Everything here reads the graph resolved for the turn, so a question about
//! the past sees recorded evidence. Settings are stripped of credentials,
//! headers and URL queries before they leave this file.
use super::*;
use auto_core::views::csv_rows;
use std::collections::HashSet;

const MAX_FILE: i64 = 2 * 1024 * 1024;
const MAX_REPLY: usize = 14_000;

pub(super) struct Desk<'a> {
    pub s: &'a AppState,
    pub pid: &'a str,
    pub actor: &'a str,
    pub g: &'a Value,
    pub past: bool,
}
struct Doc {
    name: String,
    path: std::path::PathBuf,
    sha256: String,
    size: i64,
    state: &'static str,
}

fn elems(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_owned();
    }
    s.chars().take(n).collect::<String>() + "…"
}
fn when(ms: &Value) -> Value {
    ms.as_i64()
        .and_then(chrono::DateTime::<chrono::Utc>::from_timestamp_millis)
        .map(|t| json!(t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)))
        .unwrap_or(Value::Null)
}
/// Rules written by a model run in the production evaluator, whose standard
/// library can read the host environment and stop the process. Refuse both.
pub(super) fn guard_rule(expr: &str) -> CoreResult<()> {
    let chars: Vec<char> = expr.chars().collect();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut i = 0;
    while i < chars.len() {
        if !word(chars[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && word(chars[i]) {
            i += 1;
        }
        let name: String = chars[start..i].iter().collect();
        if !matches!(name.as_str(), "env" | "ENV" | "halt" | "halt_error") {
            continue;
        }
        let field = start > 0 && chars[start - 1] == '.' && (start < 2 || chars[start - 2] != '.');
        // `{env: 1}` only names a field. `.[env:2]` would evaluate it.
        let key = chars[i..].iter().find(|c| !c.is_whitespace()) == Some(&':')
            && chars[..start].iter().rev().find(|c| !c.is_whitespace()) == Some(&'{');
        if !field && !key {
            return Err(invalid(&format!("{name} is unavailable in a rule.")));
        }
    }
    Ok(())
}
/// Settings as a person would describe them, without anything secret.
fn clean(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(k, _)| {
                    let k = k.to_lowercase();
                    !["secret", "credential", "token", "password", "header", "authorization", "cookie", "api_key"]
                        .iter()
                        .any(|w| k.contains(w))
                })
                .map(|(k, v)| (k.clone(), clean(v)))
                .collect(),
        ),
        Value::Array(a) => json!(a.iter().take(40).map(clean).collect::<Vec<_>>()),
        Value::String(s) if s.starts_with("http://") || s.starts_with("https://") => {
            let base = s.split(['?', '#']).next().unwrap_or("");
            json!(match base.split_once("://") {
                Some((scheme, rest)) => {
                    let (host, path) = rest.split_once('/').map_or((rest, None), |(h, p)| (h, Some(p)));
                    let host = host.rsplit('@').next().unwrap_or("");
                    format!("{scheme}://{host}{}", path.map(|p| format!("/{p}")).unwrap_or_default())
                }
                None => base.to_owned(),
            })
        }
        Value::String(s) => json!(clip(s, 2000)),
        _ => v.clone(),
    }
}

pub(super) fn specs() -> Vec<Value> {
    let tool = |name: &str, about: &str, props: Value, required: Value| {
        json!({"type":"function","function":{"name":name,"description":about,
            "parameters":{"type":"object","properties":props,"required":required,"additionalProperties":false}}})
    };
    let named = json!({"type":"string","description":"Exact tool name from the project"});
    vec![
        tool("inspect_tool", "Open one tool: its settings, inputs, outputs, files and its latest runs with full error messages.",
            json!({"tool":named}), json!(["tool"])),
        tool("read_file", "Read the actual contents of a tool's file, including what a publish tool currently shows. Use `query` to filter, count or aggregate every row exactly instead of estimating from a page.",
            json!({"tool":named,
                "file":{"type":"string","description":"File name. Omit when the tool has one file."},
                "query":{"type":"string","description":"Optional jq expression over the whole parsed file. CSV is an array of objects with string values. Example: [.[] | select(.status == \"active\")] | length"},
                "offset":{"type":"integer","minimum":0},
                "limit":{"type":"integer","minimum":1,"maximum":100}}), json!(["tool"])),
        tool("recent_runs", "List recent runs across the project with outcomes, times and errors.",
            json!({"tool":named,"failed_only":{"type":"boolean"}}), json!([])),
        tool("recent_changes", "List what people and AUTO changed recently, newest first. Pass two cursors from an earlier call to compare those moments in detail.",
            json!({"from":{"type":"string"},"to":{"type":"string"}}), json!([])),
        tool("test_rule", "Run a jq rule on real saved data without changing anything. Always do this before proposing a rule. Give `tool` to use the current inputs of an existing transform, or `from` to use the output of the tool the new transform would read.",
            json!({"expression":{"type":"string"},"tool":named,"from":named,"file":{"type":"string"}}), json!(["expression"])),
    ]
}

impl Desk<'_> {
    pub fn find(&self, name: &str) -> CoreResult<&Value> {
        let name = name.trim();
        elems(&self.g["boxes"])
            .find(|b| txt(b, "name") == name)
            .or_else(|| elems(&self.g["boxes"]).find(|b| txt(b, "name").eq_ignore_ascii_case(name)))
            .ok_or_else(|| {
                let all = elems(&self.g["boxes"])
                    .take(40)
                    .map(|b| txt(b, "name"))
                    .collect::<Vec<_>>()
                    .join(", ");
                invalid(&format!("No tool is called {name}. The tools are: {all}."))
            })
    }
    fn name(&self, id: &Value) -> Value {
        elems(&self.g["boxes"])
            .find(|b| b["id"] == *id)
            .map(|b| b["name"].clone())
            .unwrap_or_default()
    }
    fn docs(&self, b: &Value) -> CoreResult<Vec<Doc>> {
        let mut found: Vec<Doc> = vec![];
        let id = txt(b, "id").to_owned();
        self.s.db.read(|c| {
            let mut add = |name: String, rel: &str, sha256: String, size: i64, state| {
                if !found.iter().any(|d| d.name == name) {
                    found.push(Doc { name, path: self.s.fs_store.resolve_rel(rel), sha256, size, state })
                }
            };
            // What readers see right now comes before the attempt that produced it.
            for cap in elems(&self.g["slots"]).filter(|cap| cap["box_id"] == b["id"]) {
                for (slot, v) in cap["slots"].as_object().into_iter().flatten() {
                    if let Some(f) = queries::get_file_record(c, txt(v, "file_id"))? {
                        add(slot.clone(), &f.rel_path, f.sha256, f.byte_size, "published")
                    }
                }
            }
            if !self.past {
                let mut q = c.prepare("SELECT display_name,rel_path,sha256,byte_size FROM asset_drafts WHERE box_id=? AND op='upsert' AND (uploaded_by IS NULL OR uploaded_by=?) LIMIT 20")?;
                let mut r = q.query(params![id, self.actor])?;
                while let Some(x) = r.next()? {
                    add(x.get(0)?, &x.get::<_, String>(1)?, x.get(2)?, x.get(3)?, "added, not yet run")
                }
            }
            if let Some(generation) = b["current_generation_id"].as_str() {
                for f in queries::list_generation_files(c, generation)? {
                    add(f.display_name, &f.rel_path, f.sha256, f.byte_size, "current")
                }
            }
            Ok(())
        })?;
        Ok(found)
    }
    fn parse(&self, d: &Doc) -> CoreResult<Value> {
        if d.size > MAX_FILE {
            return Err(invalid(&format!("{} is larger than the 2 MB lookup limit.", d.name)));
        }
        let bytes = std::fs::read(&d.path)?;
        if sha256_hex(&bytes) != d.sha256 {
            return Err(invalid(&format!("{} failed its integrity check.", d.name)));
        }
        let name = d.name.to_lowercase();
        if name.ends_with(".csv") {
            return Ok(Value::Array(csv_rows(&bytes)?));
        }
        if let Ok(v) = serde_json::from_slice(&bytes) {
            return Ok(v);
        }
        let Ok(text) = String::from_utf8(bytes) else {
            return Err(invalid(&format!("{} is not a text file.", d.name)));
        };
        if name.ends_with(".jsonl") {
            if let Ok(rows) = text.lines().filter(|l| !l.trim().is_empty()).map(serde_json::from_str).collect::<Result<Vec<Value>, _>>() {
                return Ok(Value::Array(rows));
            }
        }
        Ok(json!(text))
    }
    fn pick(&self, b: &Value, file: &str) -> CoreResult<Doc> {
        let docs = self.docs(b)?;
        if docs.is_empty() {
            return Err(invalid(&format!("{} has no files yet. It has not produced a result.", txt(b, "name"))));
        }
        let names = docs.iter().map(|d| d.name.clone()).collect::<Vec<_>>();
        let many = docs.len() > 1 && file.is_empty() && docs.iter().any(|d| d.name != "table.json");
        let mut docs = docs.into_iter().filter(|d| {
            if file.is_empty() { !many || d.name != "table.json" } else { d.name.eq_ignore_ascii_case(file) }
        });
        let first = docs.next();
        if file.is_empty() && docs.next().is_some() {
            return Err(invalid(&format!("Choose one file: {}.", names.join(", "))));
        }
        first.ok_or_else(|| invalid(&format!("No file is called {file}. The files are: {}.", names.join(", "))))
    }
    fn runs(&self, id: Option<&str>, failed: bool, n: usize) -> Vec<Value> {
        elems(&self.g["executions"])
            .filter(|x| id.is_none_or(|id| x["box_id"] == id) && (!failed || x["state"] == "failed"))
            .take(n)
            .map(|x| {
                let mut v = json!({"tool":self.name(&x["box_id"]),"outcome":x["state"],
                    "started":when(&x["started_at"]),"finished":when(&x["finished_at"])});
                if x["state"] == "failed" {
                    v["error"] = json!(clip(&format!("{}: {}", txt(x, "error_code"), txt(x, "error_detail")), 900))
                }
                v
            })
            .collect()
    }
    /// The saved input a transform would receive if it ran now.
    pub fn input_for(&self, cfg: &Value, edges: &[(String, String, String)]) -> CoreResult<Option<Value>> {
        let collection = cfg["mode"] == "collection";
        let mut all = json!({});
        for (source, alias, filter) in edges {
            let Some(b) = elems(&self.g["boxes"]).find(|b| b["id"] == source.as_str()) else {
                return Ok(None);
            };
            let docs = self.docs(b)?;
            let mut hit = false;
            for d in docs.iter().filter(|d| filter.is_empty() || d.name == *filter) {
                let v = self.parse(d)?;
                if !collection {
                    return Ok(Some(v));
                }
                all[alias][&d.name] = v;
                hit = true;
            }
            if !hit {
                return Ok(None);
            }
        }
        Ok((collection && !edges.is_empty()).then_some(all))
    }
    pub fn incoming(&self, id: &str) -> Vec<(String, String, String)> {
        elems(&self.g["edges"])
            .filter(|e| e["dest_box_id"] == id && e["kind"] == "data" && e["enabled"] != false)
            .map(|e| (txt(e, "source_box_id").into(), txt(e, "alias").into(), txt(e, "filename_filter").into()))
            .collect()
    }
    pub fn evaluate(&self, expr: &str, input: Value) -> CoreResult<Value> {
        guard_rule(expr)?;
        if expr.len() > 4096 {
            return Err(invalid("Keep the rule under 4096 characters."));
        }
        let (out, _) = auto_apps::transform::preview_jaq(expr, input, "json", 2000)
            .map_err(|e| invalid(&format!("The rule failed on the saved data: {}", clip(&e.to_string(), 700))))?;
        Ok(serde_json::from_str(&out).unwrap_or_else(|_| json!(out)))
    }
    fn page(&self, d: &Doc, v: &Value, offset: usize, limit: usize) -> Value {
        let mut out = json!({"file":d.name,"state":d.state});
        match v {
            Value::Array(rows) => {
                let mut page: Vec<_> = rows.iter().skip(offset).take(limit).cloned().collect();
                while page.len() > 1 && json!(page).to_string().len() > MAX_REPLY {
                    page.truncate(page.len() / 2)
                }
                out["total_rows"] = json!(rows.len());
                out["showing_from"] = json!(offset);
                out["complete"] = json!(offset == 0 && page.len() == rows.len());
                out["rows"] = json!(page);
            }
            Value::String(s) => {
                let part: String = s.chars().skip(offset).take(8000).collect();
                out["complete"] = json!(offset == 0 && part.len() == s.len());
                out["text"] = json!(part);
            }
            _ => out["content"] = v.clone(),
        }
        out
    }

    /// Returns the evidence for the model and a short line for the person waiting.
    pub fn run(&self, call: &str, a: &Value) -> (Value, Value) {
        let label = match call {
            "inspect_tool" => format!("Opened {}", txt(a, "tool")),
            "read_file" if !txt(a, "file").is_empty() => format!("Read {}", txt(a, "file")),
            "read_file" => format!("Read {}", txt(a, "tool")),
            "recent_runs" => "Checked recent runs".into(),
            "recent_changes" => "Checked recent changes".into(),
            "test_rule" => "Tested a rule on saved data".into(),
            _ => "Looked something up".into(),
        };
        let target = [txt(a, "tool"), txt(a, "from")]
            .into_iter()
            .filter(|n| !n.is_empty() && call != "recent_changes")
            .find_map(|n| self.find(n).ok())
            .map(|b| b["id"].clone());
        let result = self.look(call, a).unwrap_or_else(|e| {
            json!({"error":match e {
                CoreError::Validation(m) => m,
                _ => "That could not be read.".into(),
            }})
        });
        let result = if result.to_string().len() > MAX_REPLY * 2 {
            json!({"error":"That result is too large. Ask for a smaller part, for example with read_file and a query."})
        } else {
            result
        };
        (result, json!({"label":clip(&label, 90),"box_id":target}))
    }
    fn look(&self, call: &str, a: &Value) -> CoreResult<Value> {
        match call {
            "inspect_tool" => {
                let b = self.find(txt(a, "tool"))?;
                let handles = super::provider::connection_handles(self.g);
                let side = |key: &str, other: &str| {
                    handles
                        .iter()
                        .filter(|(_, e)| e[key] == b["id"])
                        .map(|(h, e)| json!({"connection":h,"tool":self.name(&e[other]),"kind":e["kind"],"alias":e["alias"],"file":e["filename_filter"]}))
                        .collect::<Vec<_>>()
                };
                Ok(json!({"name":b["name"],"type":b["app_id"],"on":b["enabled"],"settings":clean(&b["config"]),
                    "inputs":side("dest_box_id","source_box_id"),"outputs":side("source_box_id","dest_box_id"),
                    "files":self.docs(b)?.iter().map(|d|json!({"name":d.name,"bytes":d.size,"state":d.state})).collect::<Vec<_>>(),
                    "recent_runs":self.runs(b["id"].as_str(), false, 6)}))
            }
            "read_file" => {
                let d = self.pick(self.find(txt(a, "tool"))?, txt(a, "file"))?;
                let v = self.parse(&d)?;
                let offset = a["offset"].as_u64().unwrap_or(0) as usize;
                let limit = a["limit"].as_u64().unwrap_or(30).clamp(1, 100) as usize;
                let query = txt(a, "query").trim();
                if query.is_empty() {
                    return Ok(self.page(&d, &v, offset, limit));
                }
                let mut out = self.page(&d, &self.evaluate(query, v)?, offset, limit);
                out["query"] = json!(query);
                Ok(out)
            }
            "recent_runs" => {
                let id = match txt(a, "tool") {
                    "" => None,
                    n => self.find(n)?["id"].as_str(),
                };
                Ok(json!({"runs":self.runs(id, a["failed_only"] == true, 20)}))
            }
            "recent_changes" => {
                let (from, to) = (txt(a, "from"), txt(a, "to"));
                if !from.is_empty() && !to.is_empty() {
                    let d = self.s.db.read(|c| history::diff(c, self.pid, from, to))?;
                    let names = |path: &str| {
                        elems(&self.g["boxes"])
                            .fold(path.to_owned(), |p, b| p.replace(txt(b, "id"), txt(b, "name")))
                    };
                    let changes = elems(&d["changes"])
                        .filter(|x| x["category"] != "presentation")
                        .take(30)
                        .map(|x| json!({"what":names(txt(x,"path")),"change":x["op"],
                            "before":clip(&clean(&x["before"]).to_string(),500),"after":clip(&clean(&x["after"]).to_string(),500)}))
                        .collect::<Vec<_>>();
                    return Ok(json!({"changes":changes}));
                }
                let seq = self.g["seq"].as_i64().unwrap_or(i64::MAX - 1);
                let h = self.s.db.read(|c| history::history(c, self.pid, seq + 1, 30))?;
                Ok(json!({"changes":elems(&h["history"]).map(|e| json!({"cursor":e["cursor"],"at":when(&e["recorded_at_ms"]),"kind":e["kind"],"note":e["message"]})).collect::<Vec<_>>()}))
            }
            "test_rule" => {
                let expr = txt(a, "expression").trim();
                let input = if !txt(a, "tool").is_empty() {
                    let b = self.find(txt(a, "tool"))?;
                    self.input_for(&b["config"], &self.incoming(txt(b, "id")))?
                        .ok_or_else(|| invalid("That tool has no saved inputs yet. Run the tools before it first."))?
                } else {
                    self.parse(&self.pick(self.find(txt(a, "from"))?, txt(a, "file"))?)?
                };
                let out = self.evaluate(expr, input)?;
                let rows = out.as_array().map(Vec::len);
                let text = out.to_string();
                Ok(json!({"works":true,"rows":rows,"output":clip(&text, 5000)}))
            }
            _ => Err(invalid("Unknown lookup")),
        }
    }
    pub fn taken(&self) -> HashSet<String> {
        elems(&self.g["boxes"]).map(|b| txt(b, "name").to_lowercase()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rules_cannot_reach_the_host() {
        for bad in ["env", "env.HOME", "[.[]|{a:env}]", "\"\\(env)\"", "halt", ". | halt_error(1)", "$ENV", "..env", ".[env:2]", "{env}"] {
            assert!(guard_rule(bad).is_err(), "{bad}");
        }
        for good in [".env", "[.[] | select(.env == 1)]", "{env: .x}", ".environment", "[.[]|.halted]"] {
            assert!(guard_rule(good).is_ok(), "{good}");
        }
    }
    #[test]
    fn settings_never_carry_credentials() {
        let v = clean(&json!({"url":"https://me:pw@example.org/a?key=1#x","headers":[{"name":"X","value":"s"}],
            "api_key_secret":"K","expression":".a","nested":{"password":"p","keep":1}}));
        assert_eq!(v, json!({"url":"https://example.org/a","expression":".a","nested":{"keep":1}}));
    }
}
