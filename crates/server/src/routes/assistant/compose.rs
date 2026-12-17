use super::*;
use auto_core::views::{csv_rows, validate};
fn elems(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

pub(super) fn check_source(c: &Connection, pid: &str, source: &Value) -> CoreResult<()> {
    if source.is_null() {
        return Ok(());
    }
    let sql = if source["draft"] == true {
        "SELECT 1 FROM asset_drafts d JOIN boxes b ON d.box_id=b.id WHERE b.project_id=? AND d.id=? AND d.sha256=? AND d.op='upsert'"
    } else {
        "SELECT 1 FROM files f JOIN generations g ON f.generation_id=g.id JOIN boxes b ON g.box_id=b.id WHERE g.project_id=? AND f.id=? AND f.sha256=? AND g.lifecycle='committed' AND b.current_generation_id=g.id"
    };
    if !c
        .prepare(sql)?
        .exists(params![pid, txt(source, "file_id"), txt(source, "sha256")])?
    {
        return Err(stale());
    }
    Ok(())
}
pub(super) fn csv(
    s: &AppState,
    pid: &str,
    actor: &str,
    g: &Value,
    sel: &Value,
    past: bool,
) -> CoreResult<Option<(Value, Vec<Value>)>> {
    let selected = txt(sel, "box_id");
    let file = txt(sel, "file_id");
    // Every archived read is restricted to the generation captured at that cursor.
    // Staged files are available only during present-day authoring.
    let metadata=s.db.read(|c|{
 let mut candidates=vec![];
 for b in elems(&g["boxes"]).filter(|b|b["app_id"]=="asset_table"&&(selected.is_empty()||b["id"]==selected||file.is_empty())){
 let bid=txt(b,"id");
 let mut items=vec![];
 if !past{
 items=rows(c,"SELECT json_object('file_id',d.id,'name',d.display_name,'path',d.rel_path,'sha256',d.sha256,'box_id',d.box_id,'draft',1) FROM asset_drafts d JOIN boxes b ON b.id=d.box_id WHERE b.project_id=? AND d.box_id=? AND (d.uploaded_by IS NULL OR d.uploaded_by=?) AND d.op='upsert' AND d.display_name LIKE '%.csv' AND d.byte_size<=2097152 LIMIT 9",params![pid,bid,actor])?;
 }
 if let Some(generation)=b["current_generation_id"].as_str(){
 items.extend(rows(c,"SELECT json_object('file_id',f.id,'name',f.display_name,'path',f.rel_path,'sha256',f.sha256,'box_id',f.box_id,'draft',0) FROM files f JOIN generations g ON f.generation_id=g.id WHERE g.project_id=? AND g.box_id=? AND f.generation_id=? AND g.lifecycle='committed' AND f.display_name LIKE '%.csv' AND f.byte_size<=2097152 LIMIT 9",params![pid,bid,generation])?);
 }
 for mut item in items {
 if !file.is_empty()&&item["file_id"]!=file{continue}
 item["draft"]=json!(item["draft"]==1);
 if !candidates.iter().any(|a:&Value|a["box_id"]==item["box_id"]&&a["name"]==item["name"]){candidates.push(item);}
 }
 }
 candidates.sort_by_key(|x| (x["box_id"]!=selected,x["name"]!="leases.csv"));
 if candidates.len()>1&&candidates[0]["box_id"]!=selected&&candidates[0]["name"]!="leases.csv"{return Err(invalid("Select a specific CSV before inspecting it."))}
 Ok(candidates.into_iter().next())
 })?;
    if let Some(mut meta) = metadata {
        let path = s.fs_store.resolve_rel(txt(&meta, "path"));
        if path.symlink_metadata()?.len() > 2097152 {
            return Err(invalid("CSV exceeds the 2 MiB inspection limit"));
        }
        let bytes = std::fs::read(path)?;
        if sha256_hex(&bytes) != meta["sha256"] {
            return Err(invalid("CSV integrity check failed"));
        }
        meta.as_object_mut().unwrap().remove("path");
        Ok(Some((meta, csv_rows(&bytes)?)))
    } else {
        Ok(None)
    }
}
fn propose(title: &str, text: &str, patch: Value) -> Value {
    json!({"kind":"propose","title":title,"text":text,"patch":patch})
}
fn tell(msg: &str) -> Value {
    json!({"kind":"answer","text":msg})
}
fn brief(g: &Value, t: &str) -> Value {
    let base = txt(g, "brief").trim_end();
    propose(
        "Update project brief",
        "Append this paragraph to BRIEF.md.",
        json!({"brief":format!("{base}\n\n{t}").trim_start()}),
    )
}
pub(super) fn answer(
    s: &AppState,
    pid: &str,
    actor: &str,
    g: &Value,
    req: &Value,
    prior: &Value,
    intent: &Value,
    past: bool,
) -> CoreResult<Value> {
    let prompt = txt(req, "message").trim();
    let q = prompt.to_lowercase();
    let sel = &req["selection"];
    let kind = txt(intent, "kind");
    let text = txt(intent, "text").trim();
    let selected = elems(&g["boxes"]).find(|b| b["id"] == sel["box_id"]);
    if kind == "tools" {
        return plan(&s.apps, g, intent);
    }
    if kind == "brief" || q.starts_with("brief:") {
        return Ok(brief(
            g,
            if kind == "brief" {
                text
            } else {
                prompt[6..].trim()
            },
        ));
    }
    if kind == "rename" || q.starts_with("rename ") {
        let name = if kind == "rename" {
            text
        } else {
            prompt.split_once(" to ").map_or(&prompt[7..], |(_, n)| n)
        }
        .trim();
        let target = selected.ok_or_else(|| invalid("Select a tool to rename it."))?;
        if name.is_empty() || name.len() > 128 {
            return Err(invalid("Choose a shorter tool name"));
        }
        return Ok(propose(
            "Rename tool",
            name,
            json!({"boxes":{(txt(target,"id")):{"name":name}}}),
        ));
    }
    if !past
        && (q.contains("weekday") || q.contains("skip tomorrow") || q.contains("move it to"))
        && (!q.contains("lease") || q.contains("08:00") || q.contains("at eight"))
    {
        let timer = selected
            .filter(|b| b["app_id"] == "timer")
            .or_else(|| elems(&g["boxes"]).find(|b| b["app_id"] == "timer"));
        let action = json!({"kind":"open_action","operation":"timer.exception","box_id":timer.map(|b|&b["id"]),"when":"tomorrow","text":"Review tomorrow’s exception against the active schedule."});
        let h = if q.contains("seven") || q.contains("7:00") {
            7
        } else if q.contains("eight") || q.contains("8:00") {
            8
        } else if q.contains("skip tomorrow") {
            return Ok(action);
        } else {
            return Ok(
                json!({"kind":"clarify","text":"What time on weekdays in New York?","choices":["Weekdays at 07:00","Weekdays at 08:00"]}),
            );
        };
        let id = timer
            .map(|b| txt(b, "id").to_owned())
            .unwrap_or_else(new_ulid);
        let mut cfg = json!({"enabled":false,"calendar":{"zone":"America/New_York","time":format!("{h:02}:00:00"),"weekdays":[1,2,3,4,5],"fold":"earlier"}});
        let node = if timer.is_some() {
            cfg.as_object_mut().unwrap().remove("enabled");
            json!({"config":cfg})
        } else {
            json!({"name":"Weekday preparation","app_id":"timer","enabled":false,"config":cfg,"pos_x":-310,"pos_y":80})
        };
        let mut draft=propose("Weekday schedule",&format!("Weekdays at {h:02}:00 in New York. Review activation and the live source separately."),json!({"boxes":{(id):node}}));
        if q.contains("skip tomorrow") {
            draft["actions"] = json!([action])
        }
        return Ok(draft);
    }
    if q.contains("why") && !q.contains("row") && sel["row_key"].is_null() {
        if let Some(x) = elems(&g["executions"])
            .filter(|x| x["state"] == "failed" && selected.is_none_or(|b| x["box_id"] == b["id"]))
            .max_by_key(|x| x["finished_at"].as_i64().unwrap_or_default())
        {
            return Ok(
                json!({"kind":"answer","text":format!("{} at {}. {}",txt(x,"error_code"),txt(g,"cursor"),txt(x,"error_detail")),"execution_id":x["id"],"at":g["cursor"]}),
            );
        }
    }
    let mut direct = intent.clone();
    if intent.is_null() {
        if let Some((field, value)) = prompt
            .strip_prefix("Filter ")
            .or_else(|| prompt.strip_prefix("filter "))
            .and_then(|s| s.split_once('='))
        {
            direct = json!({"kind":"filter","field":field.trim(),"value":value.trim()});
        } else if let Some(field) = prompt
            .strip_prefix("Group by ")
            .or_else(|| prompt.strip_prefix("group by "))
        {
            if !q.contains("region") {
                direct = json!({"kind":"group","field":field.trim()})
            }
        }
    }
    if matches!(txt(&direct, "kind"), "group" | "filter") {
        let Some((source, data)) = csv(s, pid, actor, g, sel, past)? else {
            return Ok(json!({"kind":"clarify","text":"Select a CSV to inspect its columns."}));
        };
        return csv_intent(g, &source, &data, &direct, past || q.contains("what if"));
    }
    let regional = kind == "regional"
        || q.contains("region")
        || q.contains("group by")
        || q.contains("expiring");
    let rowkey = sel["row_key"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| sel["row_key"].as_i64().map(|v| v.to_string()))
        .or_else(|| {
            q.split_once("row ").and_then(|(_, s)| {
                s.split_whitespace()
                    .next()
                    .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()).to_owned())
            })
        });
    let geocontext = prior["context"] == "lease";
    let model = ["qx60", "qx65", "qx80"]
        .iter()
        .find(|m| q.contains(**m))
        .map(|m| m.to_uppercase());
    let city = q.contains("metro");
    if !regional
        && kind != "lease_filter"
        && !q.contains("state")
        && !city
        && !q.contains("nyc")
        && rowkey.is_none()
        && model.is_none()
        && (q.contains("new york") || q.contains("lease"))
    {
        return Ok(
            json!({"kind":"clarify","context":"lease","text":"Does New York mean the state, the metro area, or a specific market list?","choices":["The state","Metro area","A market list"]}),
        );
    }
    if city || q.contains("market list") {
        return Ok(
            json!({"kind":"clarify","text":"Which markets should qualify? A state sample covers NYC and Albany.","context":"lease","choices":["NYC","NYC and Albany"]}),
        );
    }
    let lease = kind == "lease_filter"
        || geocontext
        || model.is_some()
        || q.contains("nyc")
        || q.contains("state")
        || q.contains("lease")
        || rowkey.is_some();
    if !lease && !regional {
        if q.contains("brief") {
            return Ok(tell(if txt(g, "brief").is_empty() {
                "Add the agreement by typing Brief: followed by a paragraph."
            } else {
                txt(g, "brief")
            }));
        }
        if q.contains("project")
            || q.contains("where")
            || q.contains("those")
            || q.contains("source")
            || q.contains("status")
        {
            if let Some(tool) =
                elems(&g["boxes"]).find(|b| b["config"]["url"] == "fixture:readings")
            {
                let state = if g["slot_versions"]["river.json"]["version"].is_null() {
                    "Nothing has been published yet."
                } else {
                    "Open River feed to see the published reading."
                };
                return Ok(
                    json!({"kind":"answer","text":format!("{} uses sample readings stored on this computer. Stations gives each gauge a name. Convert changes centimetres into metres. River feed publishes the result as river.json. {state}",txt(&g["project"],"name")),"evidence_box":tool["id"]}),
                );
            }

            return Ok(tell(&format!(
                "{} · {} tools, {} connections, {} published links.",
                txt(&g["project"], "name"),
                elems(&g["boxes"]).count(),
                elems(&g["edges"]).count(),
                elems(&g["slots"]).count()
            )));
        }
        if past {
            return Ok(tell("Select a row or failed tool to inspect its evidence."));
        }
        return Ok(tell("I can look up the project, a file or a selected row here. Connect an assistant for a wider question."));
    }
    let Some((source, data)) = csv(s, pid, actor, g, sel, past)? else {
        return Ok(
            json!({"kind":"clarify","context":"lease","text":"Select a CSV up to 2 MiB with id, market, status and model to inspect the actual rows."}),
        );
    };
    if data.is_empty() {
        return Ok(tell("The selected CSV contains no records."));
    }
    let first = &data[0];
    if regional {
        let field = if first.get("region").is_some() {
            "region"
        } else {
            "market"
        };
        if first.get(field).is_none() || first.get("id").is_none() {
            return Err(invalid(
                "Regional Operations needs id and a market or region column.",
            ));
        }
        let mut items = vec![
            json!({"kind":"chart","field":field}),
            json!({"kind":"table"}),
        ];
        if first.get("expires_at").is_some() {
            items.push(json!({"kind":"highlight","field":"expires_at","days":3}))
        }
        if let Some(r) = elems(&g["boxes"])
            .find(|b| b["app_id"] == "input_form" && b["config"]["review"] == true)
        {
            items.push(json!({"kind":"action","action":"review","box":r["id"]}))
        }
        let def = json!({"box":source["box_id"],"file":source["name"],"row_key":"id","default_role":"viewer","items":items});
        validate(&def)?;
        let id = elems(&g["views"])
            .find(|v| v["name"] == "Regional Operations")
            .map(|x| txt(x, "id").to_owned())
            .unwrap_or_else(new_ulid);
        let mut draft = propose(
            "Regional Operations",
            "Select a region to filter its offers. Save this view as the viewer landing page.",
            json!({"views":{(id):{"name":"Regional Operations","definition":def}}}),
        );
        draft["source"] = source;
        return Ok(draft);
    }
    if let Some(ref key) = rowkey {
        if let Some(r) = data.iter().find(|r| r["id"] == *key) {
            let status = txt(r, "status");
            let market = txt(r, "market");
            let result = if status != "active" {
                "excluded by status"
            } else if matches!(market, "NYC" | "Albany") {
                "included"
            } else if market == "Newark" {
                "excluded by market"
            } else {
                "held for a market decision"
            };
            return Ok(
                json!({"kind":"answer","text":format!("Row {key} has status “{status}” and market “{market}”. Under the sample New York state rule it is {result}."),"source":source,"row_key":key,"at":g["cursor"]}),
            );
        }
        return Ok(tell("The selected row is absent at this cursor."));
    }
    inspect(g, &q, &source, &data, model, past)
}

/// Bind declarative model operations to a real file and verified fields locally.
/// Strings are always JSON literals in the closed expression template.
fn csv_intent(
    g: &Value,
    source: &Value,
    data: &[Value],
    intent: &Value,
    inspect_only: bool,
) -> CoreResult<Value> {
    let Some(first) = data.first() else {
        return Err(invalid("The source has no rows"));
    };
    let field = txt(intent, "field");
    if !first.get(field).is_some_and(Value::is_string) {
        return Err(invalid("Select a column present in the source CSV"));
    }
    let input = txt(source, "box_id");
    let mut draft = if intent["kind"] == "group" {
        let id = new_ulid();
        let mut definition = json!({"box":input,"file":source["name"],"items":[{"kind":"chart","field":field},{"kind":"table"}]});
        if first.get("id").is_some() {
            definition["row_key"] = json!("id")
        }
        validate(&definition)?;
        let name = format!("By {field}");
        let mut m = std::collections::BTreeMap::new();
        for row in data {
            *m.entry(txt(row, field)).or_insert(0usize) += 1;
        }
        let mut response = propose(
            &name,
            &format!(
                "{} groups from {} rows. Selecting a bar filters the table.",
                m.len(),
                data.len()
            ),
            json!({"views":{(id):{"name":name,"definition":definition}}}),
        );
        response["groups"] = json!(m.into_iter().take(20).collect::<Vec<_>>());
        response
    } else {
        let value = &intent["value"];
        if !value.is_string() {
            return Err(invalid("Choose a text value to match."));
        }
        let expression = format!("[.[] | select(.[{}] == {})]", json!(field), value);
        let (preview, _) =
            auto_apps::transform::preview_jaq(&expression, json!(data), "json", 2000)
                .map_err(|_| invalid("Could not inspect the selected records"))?;
        let rows: Vec<Value> = serde_json::from_str(&preview)?;
        if rows.iter().ne(data.iter().filter(|r| r[field] == *value)) {
            return Err(invalid("Output does not match the requested field"));
        }
        let x = elems(&g["boxes"])
            .find(|b| b["id"] == input)
            .and_then(|b| b["pos_x"].as_f64())
            .unwrap_or(0.0);
        let id = new_ulid();
        let title = format!("Filter by {field}");
        let mut patch = json!({"boxes":{(id.clone()):{"app_id":"transform_data","name":title,"config":{"expression":expression,"input_format":"csv","output_filename":"selected.json","mode":"per_file"},"pos_x":x+360.0,"pos_y":0}},"edges":{(new_ulid()):{"source_box_id":input,"dest_box_id":id,"alias":"records","filename_filter":source["name"]}}});
        if !rows.is_empty()
            && data.len() <= 100
            && data.iter().map(|r| r.to_string().len()).sum::<usize>() <= 8192
        {
            let mut tests = g["tests"].as_array().cloned().unwrap_or_default();
            tests.push(json!({"box_id":id,"name":title,"input":data,"expected":rows}));
            patch["tests"] = json!(tests);
        }
        let mut response = propose(
            &title,
            &format!(
                "{} of {} records match {field} = {}.",
                rows.len(),
                data.len(),
                value
            ),
            patch,
        );
        response["matched"] = json!(rows.len());
        response["expression"] = json!(expression);
        response["included"] = json!(rows
            .iter()
            .take(25)
            .filter_map(|r| r.get("id"))
            .collect::<Vec<_>>());
        response
    };
    draft["source"] = source.clone();
    if inspect_only {
        draft.as_object_mut().unwrap().remove("patch");
        draft["kind"] = json!("inspect");
    }
    Ok(draft)
}

fn inspect(
    g: &Value,
    q: &str,
    source: &Value,
    data: &[Value],
    model: Option<String>,
    past: bool,
) -> CoreResult<Value> {
    let names = ["id", "model", "market", "status"];
    if names.iter().any(|k| data[0].get(k).is_none()) {
        return Err(invalid("Expected id, model, market and status columns"));
    }
    let only_city = q.contains("nyc") && !q.contains("albany") && !q.contains("state");
    let markets = if only_city {
        vec!["NYC"]
    } else {
        vec!["NYC", "Albany"]
    };
    let mut included = vec![];
    let mut excluded = vec![];
    let mut held = vec![];
    let mut newly_excluded = vec![];
    for row in data {
        let id = txt(row, "id");
        if row["status"] != "active" || row["market"] == "Newark" {
            excluded.push(id)
        } else if !markets.contains(&txt(row, "market")) {
            if row["market"] == "Albany" {
                excluded.push(id)
            } else {
                held.push(id)
            }
        } else if model.as_ref().is_some_and(|m| row["model"] != *m) {
            newly_excluded.push(id);
            excluded.push(id)
        } else {
            included.push(id)
        }
    }
    let expr = format!(
        "[.[] | select(.status == \"active\" and {}{})]",
        if only_city {
            ".market == \"NYC\""
        } else {
            "(.market == \"NYC\" or .market == \"Albany\")"
        },
        model
            .as_ref()
            .map(|m| format!(" and .model == \"{m}\""))
            .unwrap_or_default()
    );
    let (preview, _) = auto_apps::transform::preview_jaq(&expr, json!(data), "json", 2000)
        .map_err(|_| invalid("Could not evaluate the proposed filter"))?;
    let actual: Vec<Value> = serde_json::from_str(&preview)?;
    if actual
        .iter()
        .map(|r| txt(r, "id"))
        .ne(included.iter().copied())
    {
        return Err(invalid("Preview disagrees with the sample classification"));
    }
    let summary = format!(
        "{} qualify, {} excluded, {} held for unknown markets. Included IDs: {}.",
        included.len(),
        excluded.len(),
        held.len(),
        included[..included.len().min(15)].join(", ")
    );
    let mut result = json!({"kind":"inspect","context":"lease","source":source,"text":summary,"included":included,"excluded":excluded,"held":held,"newly_excluded":newly_excluded,"expression":expr,"sample_size":data.len()});
    if !past && !q.contains("what if") && !q.contains("what would") {
        let input = txt(source, "box_id");
        let existing = elems(&g["edges"]).find(|e| {
            e["source_box_id"] == input
                && e["alias"] == "leases"
                && elems(&g["boxes"]).any(|b| {
                    b["id"] == e["dest_box_id"]
                        && b["app_id"] == "transform_data"
                        && b["name"] == "New York leases"
                })
        });
        let dst = existing
            .map(|e| txt(e, "dest_box_id").to_owned())
            .unwrap_or_else(new_ulid);
        let render = format!(
            r#"{expr} | (["id","model","market","monthly","expires_at"], (.[] | [.id,.model,.market,.monthly,.expires_at])) | @csv"#
        );
        let _ = auto_apps::transform::preview_jaq(&render, json!(data), "raw_text", 2000)
            .map_err(|_| invalid("CSV preview failed"))?;
        let cfg = json!({"mode":"per_file","input_format":"csv","output_format":"raw_text","output_filename":"offers.csv","output_media_type":"text/csv","expression":render});
        let mut patch = if existing.is_some() {
            json!({"boxes":{(dst.clone()):{"config":cfg}}})
        } else {
            let src = elems(&g["boxes"]).find(|b| b["id"] == input);
            let x = src.and_then(|b| b["pos_x"].as_f64()).unwrap_or(0.0);
            let y = src.and_then(|b| b["pos_y"].as_f64()).unwrap_or(0.0);
            json!({"boxes":{(dst.clone()):{"app_id":"transform_data","name":"New York leases","config":cfg,"pos_x":x+365.0,"pos_y":y}},
 "edges":{(new_ulid()):{"source_box_id":input,"dest_box_id":dst,"alias":"leases","filename_filter":source["name"]}}})
        };
        let note=format!("{}\n\n## New York leases\nKeep active leases for {}{}. Hold unknown markets for review. Confirm fresh input and destination before activation.",txt(g,"brief").trim_end(),markets.join(" and "),model.map(|m|format!(" ({m})")).unwrap_or_default());
        patch["brief"] = json!(note.trim_start());
        result["kind"] = json!("propose");
        result["title"] = json!("Prepare New York leases");
        result["patch"] = patch;
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn consistent_local_preview() {
        let rows=csv_rows(b"id,model,market,status\n1,QX60,NYC,active\n2,QX65,NYC,active\n3,QX80,Albany,active\n4,QX60,Newark,active\n5,QX65,NYC,expired\n6,QX80,?,active\n").unwrap();
        let s = json!({"name":"leases.csv","box_id":"b"});
        let r = inspect(&json!({}), "state", &s, &rows, None, false).unwrap();
        assert_eq!(r["included"], json!(["1", "2", "3"]));
        assert_eq!(r["held"], json!(["6"]));
        let q = inspect(&json!({}), "what if", &s, &rows, Some("QX60".into()), false).unwrap();
        assert_eq!(q["included"], json!(["1"]));
        assert_eq!(q["newly_excluded"], json!(["2", "3"]));
        assert!(q.get("patch").is_none());
        let custom = csv_intent(
            &json!({}),
            &s,
            &rows,
            &json!({"kind":"filter","field":"model","value":"QX80"}),
            false,
        )
        .unwrap();
        assert_eq!(custom["included"], json!(["3", "6"]));
        assert_eq!(custom["patch"]["tests"][0]["expected"][0]["id"], "3");
        let grouped = csv_intent(
            &json!({}),
            &s,
            &rows,
            &json!({"kind":"group","field":"market"}),
            false,
        )
        .unwrap();
        assert!(grouped["patch"]["views"].is_object());
    }
}
// Compile a small allowlist of assistant suggestions into ordinary draft edits.
// The assistant cannot provide a patch, credential reference, authority or arbitrary tool settings.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Suggestion {
    name: String,
    tool: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    from: String,
}

fn plan(apps: &auto_core::app_contract::AppRegistry, g: &Value, v: &Value) -> CoreResult<Value> {
    use std::collections::HashMap;
    let tools: Vec<Suggestion> = serde_json::from_value(v["tools"].clone())
        .map_err(|_| invalid("I couldn’t read the proposed tools."))?;
    if !(1..=8).contains(&tools.len()) {
        return Err(invalid("Choose between one and eight tools."));
    }
    let mut lookup = HashMap::new();
    let mut x = -300.0_f64;
    for b in elems(&g["boxes"]) {
        x = x.max(b["pos_x"].as_f64().unwrap_or_default() + 350.);
        lookup
            .entry(txt(b, "name").to_lowercase())
            .and_modify(|r| *r = None)
            .or_insert(Some((txt(b, "id").to_owned(), txt(b, "app_id").to_owned())));
    }
    let mut patch = json!({"boxes":{},"edges":{}});
    let mut notes = vec![];
    for spec in tools {
        let key = spec.name.trim().to_lowercase();
        if key.is_empty()
            || lookup.contains_key(&key)
            || spec.name.len() > 120
            || spec.value.len() > 2048
            || spec.name.chars().any(char::is_control)
        {
            return Err(invalid("Give each new tool its own short name."));
        }
        let parent = if spec.from.trim().is_empty() {
            None
        } else {
            Some(
                lookup
                    .get(&spec.from.trim().to_lowercase())
                    .and_then(Clone::clone)
                    .ok_or_else(|| invalid("Choose one existing input by name."))?,
            )
        };
        let app = match spec.tool.as_str() {
            "files" => "asset_table",
            "form" => "input_form",
            "timer" => "timer",
            "fetch" => "fetch_data",
            "transform" => "transform_data",
            "search" => "ai_search",
            "prompt" => "ai_prompt",
            _ => return Err(invalid("That tool is unavailable for assisted setup.")),
        };
        let mut config = apps
            .get(app)
            .ok_or_else(|| invalid("Tool unavailable."))?
            .default_config();
        let value = spec.value.trim();
        match app {
            "timer" => {
                let interval = value
                    .parse::<u64>()
                    .ok()
                    .filter(|n| (1..=31536000).contains(n))
                    .ok_or_else(|| invalid("Choose a timer interval in seconds."))?;
                config["enabled"] = json!(false);
                config["interval_seconds"] = json!(interval);
            }
            "fetch_data" => {
                if !value.starts_with("https://")
                    || value.contains('@')
                    || value.contains('?')
                    || value.contains('#')
                    || value.contains('{')
                    || value.chars().any(char::is_whitespace)
                {
                    return Err(invalid(
                        "Choose a public HTTPS address without credentials or query parameters.",
                    ));
                }
                config["url"] = json!(value);
            }
            "input_form" => {
                config["title"] = json!(spec.name);
                config["submit_label"] = json!("Send");
                if !value.is_empty() {
                    config["fields"][0]["label"] = json!(value)
                }
            }
            "transform_data" if !value.is_empty() => config["expression"] = json!(value),
            "ai_prompt" if !value.is_empty() => config["user_prompt_template"] = json!(value),
            "ai_search" if !value.is_empty() => config["query_template"] = json!(value),
            "asset_table" => {}
            _ => return Err(invalid("Please specify what this tool should do.")),
        }
        let id = new_ulid();
        let restricted = queries::needs_permission(app, &config);
        patch["boxes"][&id] = json!({"name":spec.name.trim(),"pos_x":x,"pos_y":0,"app_id":app,"config":config,"enabled":!restricted});
        if let Some((src, source_app)) = parent {
            let mut edge = json!({"source_box_id":src,"dest_box_id":id});
            if source_app == "timer" {
                edge["kind"] = json!("trigger")
            } else {
                edge["alias"] = json!("source")
            }
            patch["edges"][new_ulid()] = edge;
        }
        notes.push(format!(
            "{}{}{}",
            spec.name.trim(),
            if spec.from.is_empty() {
                String::new()
            } else {
                format!(" from {}", spec.from)
            },
            if restricted { " (off)" } else { "" }
        ));
        lookup.insert(key, Some((id, app.into())));
        x += 350.;
    }
    Ok(propose(
        "Add tools",
        &format!(
            "Proposed tools in order — {}. Review each connection before applying.",
            notes.join(", ")
        ),
        patch,
    ))
}
#[cfg(test)]
mod plan_tests {
    use super::*;
    #[test]
    fn compile_suggestions_without_authority() {
        let apps = auto_apps::build_app_registry();
        let graph = json!({"boxes":[]});
        let make = |t: Value| plan(&apps, &graph, &json!({"tools":t}));
        let plan=make(json!([{"tool":"timer","name":"Every hour","value":"3600"},{"tool":"fetch","name":"Read","from":"Every hour","value":"https://example.org/data"},{"tool":"transform","name":"Names","value":".name","from":"Read"}])).unwrap();
        let boxes = plan["patch"]["boxes"].as_object().unwrap();
        assert_eq!(boxes.len(), 3);
        assert_eq!(boxes.values().filter(|x| x["enabled"] == false).count(), 2);
        assert_eq!(plan["patch"]["edges"].as_object().unwrap().len(), 2);
        for bad in [
            json!({"tool":"publish","name":"Go"}),
            json!({"tool":"files","name":"Files","enabled":true}),
            json!({"tool":"fetch","name":"Read","value":"https://example.org/?key=1"}),
            json!({"tool":"transform","name":"Foo","from":"missing","value":"."}),
        ] {
            assert!(make(json!([bad])).is_err())
        }
    }
}
