use super::*;
use auto_core::{model::CapabilitySlotTarget, review as r};
use axum::extract::Query;
use std::collections::HashMap;
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/projects/:project/executions/:execution/review",
            get(review),
        )
        .route(
            "/projects/:project/executions/:execution/submit",
            post(submit),
        )
        .route("/projects/:project/slots/:slot", get(slot))
        .route("/projects/:project/slots/:slot/actions", post(action))
        .route(
            "/projects/:project/effects/:effect/reconcile",
            post(reconcile),
        )
}
fn receipt(c: &Connection, p: &str, k: &str, n: i64) -> CoreResult<Value> {
    if n == 0 {
        return Ok(json!({"slot":k,"version":0,"file":null}));
    }
    let(b,m,e,t):(String,String,String,i64)=c.query_row("SELECT box_id,manifest,execution_id,created_at FROM slot_receipts WHERE project_id=? AND slot=? AND version=?",params![p,k,n],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?.ok_or_else(||CoreError::NotFound("slot".into()))?;
    Ok(
        json!({"slot":k,"version":n,"box_id":b,"execution_id":e,"file":serde_json::from_str::<Value>(&m)?,"time":t}),
    )
}
async fn slot(
    _: AuthUser,
    Path((p, k)): Ids,
    State(s): State<AppState>,
    Query(v): Query<HashMap<String, String>>,
) -> Res {
    Ok(Json(s.db.read(|c| {
        let pid = project(c, &p)?;
        let g = auto_core::history::graph(c, &pid, v.get("at").map(String::as_str))?;
        let n = g["slot_versions"][&k]["version"].as_i64().unwrap_or(0);
        let mut a = receipt(c, &pid, &k, n)?;
        a["cursor"] = g["cursor"].clone();
        Ok(a)
    })?))
}
fn read(s: &AppState, c: &Connection, id: &str) -> CoreResult<Vec<Value>> {
    let f = q::get_file_record(c, id)?.ok_or_else(|| CoreError::NotFound("review file".into()))?;
    if f.byte_size > 4 * 1024 * 1024 {
        return Ok(vec![
            json!({"id":id,"name":f.display_name,"size":f.byte_size,"sha256":f.sha256}),
        ]);
    }
    let buf = std::fs::read(s.fs_store.resolve_rel(&f.rel_path))?;
    if auto_core::vault::sha256_hex(&buf) != f.sha256 {
        return Err(CoreError::Conflict("file_integrity".into()));
    }
    Ok(
        auto_core::views::values(&buf, &f.display_name, &f.media_type)
            .unwrap_or_else(|_| vec![json!({"id":id,"sha256":f.sha256,"name":f.display_name})]),
    )
}
async fn review(u: AuthUser, Path((p, e)): Ids, State(s): State<AppState>) -> Res {
    Ok(Json(s.db.read(|c|{
 let pid=project(c,&p)?;
 let ex=q::get_execution(c,&e)?.filter(|x|x.project_id==pid).ok_or_else(||CoreError::NotFound("execution".into()))?;
 let(k,n,m,d):(String,i64,String,String)=c.query_row("SELECT slot,version,manifest,decision FROM review_decisions WHERE execution_id=?",[&e],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?.ok_or_else(||CoreError::NotFound("review".into()))?;
 let a=receipt(c,&pid,&k,n)?;
 let live=match a["file"]["file_id"].as_str(){Some(fid)=>read(&s,c,fid)?,None=>vec![]};
 let manifest:Value=serde_json::from_str(&m)?;
 let mut proposed=vec![];
 for item in manifest.as_array().into_iter().flatten(){if let Some(id)=item["id"].as_str(){proposed.extend(read(&s,c,id)?);}}
 let eligible=d=="pending" && r::eligible(c,&ex,&u.user_id).unwrap_or(false)&&u.has_scope("runs:trigger");
 Ok(json!({"version":1,"slot_version":n,"slot":k,"eligible":eligible,"decision":d,"baseline":a,"manifest":manifest,"proposed":proposed,"live":live}))
 })?))
}
async fn submit(
    u: AuthUser,
    Path((p, e)): Ids,
    State(s): State<AppState>,
    Json(mut v): Json<Value>,
) -> Res {
    u.require_scope("runs:trigger")?;
    let ex = s.db.read(|c| {
        let pid = project(c, &p)?;
        q::get_execution(c, &e)?
            .filter(|x| x.project_id == pid)
            .ok_or_else(|| CoreError::NotFound("execution".into()))
    })?;
    let cfg =
        s.db.read(|c| q::get_config_version(c, &ex.config_version_id))?;
    if cfg["review"] == true {
        if ex.state != auto_core::model::ExecutionState::WaitingHuman {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "review_closed",
                "Review has closed",
            ));
        }
        if !s.db.read(|c| r::eligible(c, &ex, &u.user_id))? {
            return Err(ApiError::forbidden(
                "This review requires a listed reviewer",
            ));
        }
        if v["version"] != 1 {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "review_closed",
                "Review version required",
            ));
        }
        v = json!({"values":{},"decision":v["decision"],"version":1,"comment":v["comment"]});
    } else {
        if v.get("values").is_none() {
            v = json!({"values":v})
        }
        auto_apps::input_form::normalize_submission(&cfg, &v)
            .map_err(|e| ApiError::bad_request(e.to_string()))?;
    }
    s.engine
        .submit_hitl_execution(&e, v, Some(u.user_id))
        .await
        .map_err(|e| match e {
            CoreError::Conflict(m) if m.contains("review_baseline_changed") => ApiError::new(
                StatusCode::CONFLICT,
                "review_baseline_changed",
                "Publication changed. Compare against its latest version.",
            ),
            CoreError::Conflict(m) if m.contains("waiting_human") => {
                ApiError::new(StatusCode::CONFLICT, "review_closed", "Review has closed")
            }
            e => e.into(),
        })?;
    Ok(Json(json!({"execution_id":e,"recorded":true})))
}
async fn action(
    u: AuthUser,
    Path((p, k)): Ids,
    State(s): State<AppState>,
    Json(v): Json<Value>,
) -> Res {
    u.require_scope("projects:write")?;
    if s.engine.is_restored_paused()? {
        return Err(CoreError::RestoredPaused.into());
    }
    Ok(Json(
        s.db.write(move |c| {
            let pid = project(c, &p)?;
            let n = r::version(c, &pid, &k)?;
            if n == 0 || v["expected_version"] != n {
                return Err(CoreError::Conflict("slot_version_changed".into()));
            }
            let a = receipt(c, &pid, &k, n)?;
            let b = q::get_box(c, a["box_id"].as_str().unwrap())?
                .ok_or_else(|| CoreError::NotFound("publisher".into()))?;
            let t: Option<CapabilitySlotTarget> = match v["action"].as_str() {
                Some("withdraw") => None,
                Some("republish") => {
                    if !b.enabled
                        || project_state(c, &pid)?["paused"] == true
                        || r::protected(&b.config, &k)
                    {
                        return Err(CoreError::Conflict(
                            "fresh approval or activation required".into(),
                        ));
                    }
                    let src = receipt(
                        c,
                        &pid,
                        &k,
                        v["version"]
                            .as_i64()
                            .filter(|n| *n > 0)
                            .ok_or_else(|| CoreError::Validation("version required".into()))?,
                    )?;
                    if src["box_id"] != b.id || src["file"].is_null() {
                        return Err(CoreError::Conflict("invalid slot lineage".into()));
                    }
                    let target: CapabilitySlotTarget = serde_json::from_value(src["file"].clone())?;
                    if q::get_file_record(c, &target.file_id)?.is_none() {
                        return Err(CoreError::PayloadPurged(target.file_id));
                    }
                    Some(target)
                }
                _ => {
                    return Err(CoreError::Validation(
                        "republish or withdraw required".into(),
                    ))
                }
            };
            let mut found = false;
            for cap in q::list_box_capabilities(c, &b.id)? {
                if cap.revoked_at.is_some()
                    || cap.kind != auto_core::model::CapabilityKind::PublishStable
                {
                    continue;
                }
                let mut slots = cap.slots;
                slots.remove("_default");
                if let Some(t) = &t {
                    slots.insert(k.clone(), t.clone());
                } else {
                    slots.remove(&k);
                }
                if slots.len() == 1 {
                    let only = slots.values().next().unwrap().clone();
                    slots.insert("_default".into(), only);
                }
                q::update_capability_slots(c, &cap.id, &slots, cap.expires_at, cap.max_uses)?;
                found = true;
            }
            if !found {
                return Err(CoreError::Conflict("publication revoked".into()));
            }
            let next = r::save(
                c,
                &pid,
                &k,
                &b.id,
                a["execution_id"].as_str().unwrap_or_default(),
                t.as_ref(),
            )?;
            q::append_event(
                c,
                &pid,
                Some(&b.id),
                None,
                None,
                Some(&u.user_id),
                "slot.changed",
                None,
                None,
                &json!({"slot":k,"version":next,"action":v["action"]}),
            )?;
            receipt(c, &pid, &k, next)
        })
        .await?,
    ))
}
async fn reconcile(
    u: AuthUser,
    Path((p, id)): Ids,
    State(s): State<AppState>,
    Json(v): Json<Value>,
) -> Res {
    u.require_scope("projects:write")?;
    s.db.write(move |c| {
        auto_core::engine::reconcile_effect(
            c,
            &project(c, &p)?,
            &id,
            &u.user_id,
            v["evidence"].as_str().unwrap_or_default(),
        )
    })
    .await?;
    Ok(Json(json!({"reconciled":true})))
}
