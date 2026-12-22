//! Turn a described change into one reviewable patch. The model names tools and
//! settings in plain terms. This file decides what those terms may touch: no
//! credentials, headers or review gates, and nothing external starts switched on.
use super::lookup::{guard_rule, Desk};
use super::*;
use auto_core::engine::dag::{slugify_alias, unique_edge_alias};
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Step {
    Add {
        name: String,
        #[serde(rename = "type")]
        kind: String,
        #[serde(default)]
        settings: serde_json::Map<String, Value>,
    },
    Update {
        tool: String,
        #[serde(default)]
        rename: Option<String>,
        #[serde(default)]
        settings: serde_json::Map<String, Value>,
    },
    Connect {
        from: String,
        to: String,
        #[serde(default)]
        file: Option<String>,
        #[serde(default)]
        alias: Option<String>,
    },
    Disconnect {
        from: String,
        to: String,
    },
    Remove {
        tool: String,
    },
}

pub(super) fn specs() -> Vec<Value> {
    let tool = |name: &str, about: &str, props: Value, required: Value| {
        json!({"type":"function","function":{"name":name,"description":about,
            "parameters":{"type":"object","properties":props,"required":required}}})
    };
    let s = json!({"type":"string"});
    vec![
        tool("propose_changes",
            "Show the person a change to review. It is checked first and an error comes back to you to fix. Put everything needed in one proposal, in order. Types and settings: files; timer {interval_seconds} or {calendar:{zone,time:\"08:00:00\",weekdays:[1-7]}}; form {title,description,submit_label,fields}; fetch {url,output_filename}; transform {expression,mode:per_file|collection,input_format,output_format,output_filename,display:{row_key,row_id,field,unit,label}}; search {query_template,system_prompt,max_sources}; prompt {user_prompt_template,system_prompt,output_filename}; publish {slots:[{slot_name,source_filter}],display}. A new tool needs connect steps to receive data. Connect a timer to a tool to start it on schedule.",
            json!({"title":{"type":"string","description":"Two to five words"},
                "summary":{"type":"string","description":"One or two plain sentences: what will be different and anything to watch for"},
                "steps":{"type":"array","minItems":1,"maxItems":24,"items":{"type":"object","properties":{
                    "op":{"type":"string","enum":["add","update","connect","disconnect","remove"]},
                    "name":{"type":"string","description":"add: name of the new tool"},
                    "type":{"type":"string","enum":["files","timer","form","fetch","transform","search","prompt","publish"]},
                    "tool":{"type":"string","description":"update, remove: existing tool"},
                    "rename":s,"settings":{"type":"object","description":"Only the settings to set"},
                    "from":s,"to":s,
                    "file":{"type":"string","description":"connect: only pass this file"},
                    "alias":{"type":"string","description":"connect: input name used by collection rules and {{inputs.name}}"}},
                    "required":["op"]}}}),
            json!(["title","summary","steps"])),
        tool("propose_insert",
            "Show the person a new transform placed on an existing connection between two tools. Prefer this over propose_changes for a single step in the middle of a flow. It verifies the rule on saved data.",
            json!({"summary":s,"connection":{"type":"string","description":"Handle such as c3"},"name":s,"expression":s,
                "output_filename":s,"display_field":s,"display_unit":s}),
            json!(["summary","connection","name","expression"])),
        tool("propose_view", "Show the person a chart and table of a CSV file grouped by one text column.",
            json!({"tool":s,"field":s}), json!(["tool","field"])),
        tool("propose_brief", "Show the person a paragraph to add to the project brief. Only when they ask to record something.",
            json!({"text":s}), json!(["text"])),
        tool("ask_choice", "Ask one short question when the request truly has different meanings. Give two to four short answers.",
            json!({"question":s,"choices":{"type":"array","items":s,"minItems":2,"maxItems":4}}), json!(["question","choices"])),
    ]
}

/// Map a tool call onto the typed intents that compose.rs already checks.
pub(super) fn intent(desk: &Desk, call: &str, a: &Value) -> CoreResult<Value> {
    Ok(match call {
        "propose_changes" => json!({"kind":"changes","title":a["title"],"text":a["summary"],"steps":a["steps"]}),
        "propose_insert" => {
            guard_rule(txt(a, "expression"))?;
            let mut v = json!({"kind":"insert_transform","text":a["summary"]});
            for k in ["connection", "name", "expression", "output_filename", "display_field", "display_unit"] {
                if a[k].as_str().is_some_and(|s| !s.trim().is_empty()) {
                    v[k] = a[k].clone()
                }
            }
            v
        }
        "propose_view" => json!({"kind":"group","text":"","field":a["field"],"box_id":desk.find(txt(a, "tool"))?["id"]}),
        "propose_brief" if !txt(a, "text").trim().is_empty() => json!({"kind":"brief","text":a["text"]}),
        "ask_choice" if !txt(a, "question").trim().is_empty() => json!({"kind":"clarify","text":a["question"],"choices":
            a["choices"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|s| !s.trim().is_empty() && s.len() <= 120).take(4).collect::<Vec<_>>()}),
        _ => return Err(invalid("Fill in every required part.")),
    })
}

fn app_for(kind: &str) -> CoreResult<&'static str> {
    Ok(match kind {
        "files" => "asset_table",
        "form" => "input_form",
        "timer" => "timer",
        "fetch" => "fetch_data",
        "transform" => "transform_data",
        "search" => "ai_search",
        "prompt" => "ai_prompt",
        "publish" => "publish_files",
        _ => return Err(invalid(&format!("There is no tool type called {kind}."))),
    })
}
fn allowed(app: &str) -> &'static [&'static str] {
    match app {
        "transform_data" => &["expression", "mode", "input_format", "output_format", "output_filename", "output_media_type", "display"],
        "ai_prompt" => &["user_prompt_template", "system_prompt", "output_filename"],
        "ai_search" => &["query_template", "system_prompt", "max_sources", "recency"],
        "fetch_data" => &["url", "output_filename", "display"],
        "timer" => &["interval_seconds", "calendar"],
        "input_form" => &["title", "description", "submit_label", "fields"],
        "publish_files" => &["slots", "display"],
        _ => &[],
    }
}
fn plain_name(s: &str) -> CoreResult<&str> {
    let s = s.trim();
    if s.is_empty() || s.len() > 120 || s.chars().any(char::is_control) {
        return Err(invalid("Give each tool a short name."));
    }
    Ok(s)
}
fn assign(app: &str, cfg: &mut Value, settings: &serde_json::Map<String, Value>) -> CoreResult<()> {
    for (k, v) in settings {
        if !allowed(app).contains(&k.as_str()) {
            return Err(invalid(&format!(
                "{k} cannot be changed here. The settings are: {}.",
                allowed(app).join(", ")
            )));
        }
        if k == "expression" {
            let expr = v.as_str().unwrap_or("");
            guard_rule(expr)?;
            auto_apps::transform::compile_jaq_filter(expr)
                .map_err(|e| invalid(&format!("The rule does not compile: {e}")))?;
        }
        if k == "url" {
            let u = v.as_str().unwrap_or("");
            if !u.starts_with("https://") || u.contains(['@', '?', '#', '{']) || u.chars().any(char::is_whitespace) {
                return Err(invalid("Use a public HTTPS address without credentials or query parameters."));
            }
        }
        cfg[k] = v.clone();
    }
    if app == "timer" && !settings.is_empty() {
        // One schedule at a time. The switch on the tool decides whether it runs.
        if settings.contains_key("calendar") {
            cfg.as_object_mut().unwrap().remove("interval_seconds");
        } else {
            cfg.as_object_mut().unwrap().remove("calendar");
        }
        cfg.as_object_mut().unwrap().remove("interval_ms");
    }
    if app == "publish_files" && settings.contains_key("slots") {
        cfg["mode"] = json!("stable");
    }
    Ok(())
}

struct Node {
    id: String,
    app: String,
    name: String,
    before: Option<Value>,
    cfg: Value,
    x: f64,
    y: f64,
    touched: bool,
    off: bool,
}

pub(super) fn build(desk: &Desk, v: &Value) -> CoreResult<Value> {
    let steps: Vec<Step> = serde_json::from_value(v["steps"].clone())
        .map_err(|e| invalid(&format!("A step is incomplete: {e}")))?;
    if steps.is_empty() || steps.len() > 24 {
        return Err(invalid("Use between 1 and 24 steps."));
    }
    let g = desk.g;
    let mut taken = desk.taken();
    let mut nodes: Vec<Node> = g["boxes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|b| Node {
            id: txt(b, "id").into(),
            app: txt(b, "app_id").into(),
            name: txt(b, "name").into(),
            before: Some(b["config"].clone()),
            cfg: b["config"].clone(),
            x: b["pos_x"].as_f64().unwrap_or(0.),
            y: b["pos_y"].as_f64().unwrap_or(0.),
            touched: false,
            off: false,
        })
        .collect();
    let mut edges: Vec<Value> = g["edges"].as_array().cloned().unwrap_or_default();
    let mut patch = json!({"boxes":{},"edges":{}});
    let (mut lines, mut added_edges, mut removed_edges) = (vec![], vec![], vec![]);
    let mut removed: HashSet<String> = HashSet::new();
    let at = |nodes: &[Node], removed: &HashSet<String>, name: &str| -> CoreResult<usize> {
        nodes
            .iter()
            .position(|n| n.name.eq_ignore_ascii_case(name.trim()) && !removed.contains(&n.id))
            .ok_or_else(|| {
                invalid(&format!(
                    "No tool is called {}. The tools are: {}.",
                    name.trim(),
                    nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", ")
                ))
            })
    };
    for step in steps {
        match step {
            Step::Add { name, kind, settings } => {
                let name = plain_name(&name)?.to_owned();
                if !taken.insert(name.to_lowercase()) {
                    return Err(invalid(&format!("A tool called {name} already exists. Choose another name.")));
                }
                let app = app_for(&kind)?;
                let mut cfg = desk
                    .s
                    .apps
                    .get(app)
                    .ok_or_else(|| invalid("Tool unavailable."))?
                    .default_config();
                if app == "timer" && settings.is_empty() {
                    return Err(invalid("Give the timer an interval or a calendar."));
                }
                if app == "fetch_data" && !settings.contains_key("url") {
                    return Err(invalid("Ask the person which address to read."));
                }
                assign(app, &mut cfg, &settings)?;
                lines.push(format!("Add {name}"));
                nodes.push(Node {
                    id: new_ulid(),
                    app: app.into(),
                    name,
                    before: None,
                    off: queries::needs_permission(app, &cfg),
                    cfg,
                    x: f64::NAN,
                    y: 0.,
                    touched: true,
                });
            }
            Step::Update { tool, rename, settings } => {
                let i = at(&nodes, &removed, &tool)?;
                if let Some(new) = rename.as_deref().filter(|s| !s.trim().is_empty()) {
                    let new = plain_name(new)?;
                    if !new.eq_ignore_ascii_case(&nodes[i].name) && !taken.insert(new.to_lowercase()) {
                        return Err(invalid(&format!("A tool called {new} already exists.")));
                    }
                    lines.push(format!("Rename {} to {new}", nodes[i].name));
                    nodes[i].name = new.to_owned();
                }
                if !settings.is_empty() {
                    let n = &mut nodes[i];
                    assign(&n.app.clone(), &mut n.cfg, &settings)?;
                    // A new address, schedule or published file needs a fresh decision.
                    n.off |= matches!(n.app.as_str(), "fetch_data" | "timer")
                        && ["url", "interval_seconds", "calendar"].iter().any(|k| settings.contains_key(*k))
                        || n.app == "publish_files" && settings.contains_key("slots");
                    lines.push(format!("Update {}", n.name));
                }
                nodes[i].touched = true;
            }
            Step::Connect { from, to, file, alias } => {
                let (a, b) = (at(&nodes, &removed, &from)?, at(&nodes, &removed, &to)?);
                let (src, dst) = (&nodes[a], &nodes[b]);
                if dst.app == "publish_files"
                    && dst.cfg["require_review"] == true
                    && !(src.app == "input_form" && src.cfg["review"] == true)
                {
                    return Err(invalid(&format!("{} only accepts reviewed files. Connect through its review step.", dst.name)));
                }
                let trigger = src.app == "timer";
                let used: HashSet<String> = edges
                    .iter()
                    .filter(|e| e["dest_box_id"] == dst.id.as_str())
                    .map(|e| txt(e, "alias").to_owned())
                    .collect();
                let wanted = slugify_alias(alias.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(&src.name));
                let id = new_ulid();
                let mut e = json!({"source_box_id":src.id,"dest_box_id":dst.id,"kind":if trigger{"trigger"}else{"data"},
                    "alias":unique_edge_alias(&wanted, &used)});
                if let Some(f) = file.filter(|f| !trigger && !f.trim().is_empty()) {
                    e["filename_filter"] = json!(f.trim());
                }
                lines.push(format!("Connect {} to {}", src.name, dst.name));
                patch["edges"][&id] = e.clone();
                e["id"] = json!(id);
                added_edges.push(e.clone());
                edges.push(e);
            }
            Step::Disconnect { from, to } => {
                let (a, b) = (at(&nodes, &removed, &from)?, at(&nodes, &removed, &to)?);
                let gone: Vec<Value> = edges
                    .iter()
                    .filter(|e| e["source_box_id"] == nodes[a].id.as_str() && e["dest_box_id"] == nodes[b].id.as_str())
                    .map(|e| e["id"].clone())
                    .collect();
                if gone.is_empty() {
                    return Err(invalid(&format!("{} and {} are not connected.", nodes[a].name, nodes[b].name)));
                }
                edges.retain(|e| !gone.contains(&e["id"]));
                lines.push(format!("Disconnect {} from {}", nodes[a].name, nodes[b].name));
                removed_edges.extend(gone);
            }
            Step::Remove { tool } => {
                let i = at(&nodes, &removed, &tool)?;
                let id = nodes[i].id.clone();
                if nodes[i].before.is_none() {
                    return Err(invalid("Leave out a tool instead of adding and removing it."));
                }
                let (gone, kept): (Vec<_>, Vec<_>) = edges
                    .into_iter()
                    .partition(|e| e["source_box_id"] == id.as_str() || e["dest_box_id"] == id.as_str());
                edges = kept;
                removed_edges.extend(gone.iter().map(|e| e["id"].clone()));
                lines.push(format!("Remove {}", nodes[i].name));
                patch["boxes"][&id] = Value::Null;
                removed.insert(id);
            }
        }
    }
    for id in &removed_edges {
        if let Some(id) = id.as_str() {
            if added_edges.iter().any(|e| e["id"] == id) {
                patch["edges"].as_object_mut().unwrap().remove(id);
            } else {
                patch["edges"][id] = Value::Null;
            }
        }
    }
    added_edges.retain(|e| !removed_edges.contains(&e["id"]));

    // Place new tools one column after what feeds them, clear of everything else.
    for _ in 0..nodes.len() {
        for i in 0..nodes.len() {
            if !nodes[i].x.is_nan() {
                continue;
            }
            let feeds: Vec<usize> = edges
                .iter()
                .filter(|e| e["dest_box_id"] == nodes[i].id.as_str())
                .filter_map(|e| nodes.iter().position(|n| e["source_box_id"] == n.id.as_str()))
                .collect();
            if feeds.iter().any(|&f| nodes[f].x.is_nan()) {
                continue;
            }
            let dest = edges
                .iter()
                .filter(|e| e["source_box_id"] == nodes[i].id.as_str())
                .filter_map(|e| nodes.iter().find(|n| e["dest_box_id"] == n.id.as_str() && !n.x.is_nan()))
                .next()
                .map(|n| (n.x - 350., n.y));
            let (x, mut y) = if let Some(far) = feeds.iter().copied().max_by(|a, b| nodes[*a].x.total_cmp(&nodes[*b].x)) {
                (nodes[far].x + 350., nodes[far].y)
            } else {
                dest.unwrap_or_else(|| {
                    let low = nodes.iter().filter(|n| !n.x.is_nan()).map(|n| n.y).fold(f64::NEG_INFINITY, f64::max);
                    let left = nodes.iter().filter(|n| !n.x.is_nan()).map(|n| n.x).fold(f64::INFINITY, f64::min);
                    if low.is_finite() { (left, low + 165.) } else { (-300., 0.) }
                })
            };
            while nodes.iter().any(|n| !removed.contains(&n.id) && (n.x - x).abs() < 245. && (n.y - y).abs() < 130.) {
                y += 145.
            }
            nodes[i].x = x;
            nodes[i].y = y;
        }
    }
    if nodes.iter().any(|n| n.x.is_nan()) {
        return Err(invalid("These connections form a loop."));
    }

    let mut added_boxes = vec![];
    let (mut verified, mut example, mut run_box) = (false, String::new(), Value::Null);
    let mut off = vec![];
    for n in nodes.iter().filter(|n| n.touched && !removed.contains(&n.id)) {
        if n.off {
            off.push(n.name.as_str());
        }
        let mut shown = String::new();
        if n.app == "transform_data" {
            let inputs: Vec<_> = edges
                .iter()
                .filter(|e| e["dest_box_id"] == n.id.as_str() && e["kind"] != "trigger")
                .map(|e| (txt(e, "source_box_id").to_owned(), txt(e, "alias").to_owned(), txt(e, "filename_filter").to_owned()))
                .collect();
            if let Some(input) = desk.input_for(&n.cfg, &inputs)? {
                let out = desk.evaluate(txt(&n.cfg, "expression"), input)?;
                shown = match &out {
                    Value::Array(rows) => format!("{} {}", rows.len(), if rows.len() == 1 { "row" } else { "rows" }),
                    _ => String::new(),
                };
                let first = out.as_array().and_then(|r| r.first()).unwrap_or(&out).to_string();
                if example.is_empty() {
                    let short: String = first.chars().take(180).collect();
                    example = if shown.is_empty() { format!("{}: {short}", n.name) } else { format!("{}: {shown}, starting with {short}", n.name) };
                }
                verified = true;
            }
            if run_box.is_null() {
                run_box = json!({"id":n.id,"name":n.name})
            }
        }
        if n.before.is_none() {
            patch["boxes"][&n.id] = json!({"name":n.name,"app_id":n.app,"config":n.cfg,"pos_x":n.x,"pos_y":n.y,"enabled":!n.off});
            added_boxes.push(json!({"id":n.id,"name":n.name,"app_id":n.app,"pos_x":n.x,"pos_y":n.y,"output_filename":n.cfg["output_filename"],"example":shown}));
        } else {
            let mut b = json!({"name":n.name});
            if n.before.as_ref() != Some(&n.cfg) {
                let mut cfg = n.cfg.clone();
                for (k, _) in n.before.as_ref().and_then(Value::as_object).into_iter().flatten() {
                    if n.cfg.get(k).is_none() {
                        cfg[k] = Value::Null
                    }
                }
                b["config"] = cfg;
            }
            if n.off {
                b["enabled"] = json!(false)
            }
            patch["boxes"][&n.id] = b;
        }
    }
    let note = (!off.is_empty()).then(|| {
        format!(
            "{} {} off until you turn {} on.",
            off.join(", "),
            if off.len() == 1 { "stays" } else { "stay" },
            if off.len() == 1 { "it" } else { "them" }
        )
    });
    let title = match txt(v, "title").trim() {
        "" => "Proposed change",
        t => t,
    };
    Ok(json!({"kind":"propose","title":title.chars().take(80).collect::<String>(),
        "text":if txt(v,"text").trim().is_empty(){lines.join(". ")+"."}else{txt(v,"text").trim().to_owned()},
        "patch":patch,
        "preview":{"verified":verified,"example":example,"lines":lines,"note":note,"affected_files":[],"breaking_changes":[]},
        "overlay":{"added_boxes":added_boxes,"moved_boxes":{},"removed_edges":removed_edges,"added_edges":added_edges},
        "run_box":run_box}))
}
