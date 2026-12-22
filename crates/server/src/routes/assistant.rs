//! Project-scoped assistant. The model can choose a typed intent, never a route,
//! SQL statement, script or direct edit. All accepted changes go through history.
use crate::auth::AuthUser;
use crate::state::{ApiError, ApiResult, AppState};
use auto_core::{
    db::queries,
    error::{CoreError, CoreResult},
    history, new_ulid, now_ms,
    vault::sha256_hex,
};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[path = "assistant/changes.rs"]
mod changes;
#[path = "assistant/compose.rs"]
mod compose;
#[path = "assistant/lookup.rs"]
mod lookup;
#[path = "assistant/provider.rs"]
mod provider;

type Out = ApiResult<Json<Value>>;
type Key = Path<(String, String)>;
async fn setup(u: AuthUser, State(s): State<AppState>) -> Out {
    Ok(Json(crate::ai_setup::status(
        s.loopback && !s.headless && u.is_admin(),
    )))
}
async fn connect(u: AuthUser, State(s): State<AppState>) -> Out {
    if crate::ai_setup::status(s.loopback && !s.headless && u.is_admin())["can_connect"] != true {
        return Err(ApiError::forbidden(
            "Ask the owner to connect OpenRouter at launch.",
        ));
    }
    let saved = crate::ai_setup::prompt(&s.db, &s.vault)
        .await
        .map_err(|_| ApiError::bad_request("Check the key in the AUTO terminal and try again."))?;
    let mut v = crate::ai_setup::status(true);
    v["saved"] = json!(saved);
    Ok(Json(v))
}
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/assistant", get(setup).post(connect))
        .route("/models", get(provider::models))
        .route("/models/:key", get(provider::model))
        .route(
            "/projects/:project/ai-policy",
            get(provider::get_policy).put(provider::configure),
        )
        .route(
            "/projects/:project/ai-consent",
            get(get_consent).delete(revoke_consent),
        )
        .route("/projects/:project/usage", get(provider::usage))
        .route(
            "/projects/:project/preferences/model",
            put(provider::prefer),
        )
        .route("/projects/:project/threads", post(create_thread).get(list))
        .route(
            "/projects/:project/threads/:id",
            get(get_thread).delete(delete_thread),
        )
        .route("/projects/:project/threads/:id/visibility", put(share))
        .route("/projects/:project/threads/:id/messages", post(converse))
        .route("/projects/:project/turns/:id", get(get_turn))
        .route("/projects/:project/turns/:id/cancel", post(cancel))
        .route("/projects/:project/proposals/:id", get(get_proposal))
        .route("/projects/:project/proposals/:id/apply", post(apply))
        .route("/projects/:project/proposals/:id/refresh", post(refresh))
        .route("/projects/:project/proposals/:id/dismiss", post(dismiss))
}

pub fn init(c: &Connection) -> CoreResult<()> {
    c.execute_batch(r#"
 CREATE TABLE IF NOT EXISTS assistant_prefs(
   pid TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
   actor TEXT NOT NULL, settings TEXT NOT NULL, PRIMARY KEY(pid,actor));
 CREATE TABLE IF NOT EXISTS assistant_threads(
   id TEXT PRIMARY KEY,pid TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
   owner TEXT NOT NULL,subject TEXT NOT NULL,branch TEXT NOT NULL,
   visibility TEXT NOT NULL DEFAULT 'private' CHECK(visibility IN ('private','project')), created INTEGER NOT NULL);
 CREATE INDEX IF NOT EXISTS assistant_index ON assistant_threads(pid,owner,created);
 CREATE TABLE IF NOT EXISTS assistant_turns(
   id TEXT PRIMARY KEY, thread TEXT NOT NULL REFERENCES assistant_threads(id) ON DELETE CASCADE,
   actor TEXT NOT NULL,created INTEGER NOT NULL,status TEXT NOT NULL,
   payload TEXT NOT NULL,response TEXT NOT NULL DEFAULT '{}');
 CREATE INDEX IF NOT EXISTS assistant_turn_thread ON assistant_turns(thread,created);
 CREATE TABLE IF NOT EXISTS assistant_proposals(
   id TEXT PRIMARY KEY,turn TEXT NOT NULL UNIQUE REFERENCES assistant_turns(id) ON DELETE CASCADE,
   payload TEXT NOT NULL, status TEXT NOT NULL,expires INTEGER NOT NULL);
 CREATE TABLE IF NOT EXISTS assistant_usage(
   turn TEXT PRIMARY KEY,pid TEXT NOT NULL, actor TEXT NOT NULL,created INTEGER NOT NULL,
   route TEXT NOT NULL, receipt TEXT NOT NULL,reserved INTEGER NOT NULL);
 CREATE INDEX IF NOT EXISTS assistant_daily ON assistant_usage(pid,created);
 CREATE TABLE IF NOT EXISTS assistant_consents(
   pid TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
   actor TEXT NOT NULL, route TEXT NOT NULL, categories TEXT NOT NULL,
   created INTEGER NOT NULL, PRIMARY KEY(pid,actor,route));
 UPDATE assistant_turns SET status='interrupted' WHERE status='running';
 UPDATE assistant_usage SET receipt=json_set(receipt,'$.outcome','outcome_uncertain')
   WHERE json_extract(receipt,'$.outcome')='dispatched';
 "#)?;
    Ok(())
}

fn project(s: &AppState, u: &AuthUser, key: &str) -> ApiResult<String> {
    u.require_scope("projects:read")?;
    s.db.read(|c| queries::get_project(c, key))?
        .map(|p| p.id)
        .ok_or_else(|| ApiError::not_found("Project unavailable"))
}
fn missing() -> CoreError {
    CoreError::NotFound("Conversation item unavailable".into())
}
fn stale() -> CoreError {
    CoreError::Conflict("proposal_stale".into())
}
fn invalid(s: &str) -> CoreError {
    CoreError::Validation(s.into())
}
fn txt<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn rows(c: &Connection, q: &str, args: impl rusqlite::Params) -> CoreResult<Vec<Value>> {
    let mut stmt = c.prepare(q)?;
    let mut items = vec![];
    let mut r = stmt.query(args)?;
    while let Some(row) = r.next()? {
        items.push(serde_json::from_str(
            row.get_ref(0)?
                .as_str()
                .map_err(|_| invalid("Invalid journal record"))?,
        )?)
    }
    Ok(items)
}
const THREAD:&str="SELECT json_object('id',id,'owner',owner,'subject',subject,'visibility',visibility,'created_at',created,'branch',branch,'project_id',pid) FROM assistant_threads WHERE pid=?1 AND (owner=?2 OR visibility='project')";
fn thread(c: &Connection, pid: &str, actor: &str, id: &str) -> CoreResult<Value> {
    rows(c, &format!("{THREAD} AND id=?3"), params![pid, actor, id])?
        .pop()
        .ok_or_else(missing)
}
async fn create_thread(
    u: AuthUser,
    State(s): State<AppState>,
    Path(p): Path<String>,
    Json(v): Json<Value>,
) -> Out {
    let pid = project(&s, &u, &p)?;
    let subject = v["subject"]
        .as_str()
        .unwrap_or("New conversation")
        .chars()
        .take(160)
        .collect::<String>();
    let branch = v["branch"].as_str().unwrap_or("main").to_owned();
    Ok(Json(s.db.write(move|c|{
 if branch.contains('@') || branch.is_empty(){return Err(invalid("Choose a branch name"))}
 history::graph(c,&pid,Some(&branch))?;
 let id=new_ulid();
 c.execute("INSERT INTO assistant_threads(id,pid,owner,subject,branch,created) VALUES(?,?,?,?,?,?)",params![id,pid,u.user_id,subject,branch,now_ms()])?;
 thread(c,&pid,&u.user_id,&id)
 }).await?))
}
async fn list(u: AuthUser, State(s): State<AppState>, Path(p): Path<String>) -> Out {
    let pid = project(&s, &u, &p)?;
    let items = s.db.read(|c| {
        rows(
            c,
            &format!("{THREAD} ORDER BY created DESC LIMIT 250"),
            params![pid, u.user_id],
        )
    })?;
    Ok(Json(json!({"threads":items})))
}
async fn share(
    u: AuthUser,
    State(s): State<AppState>,
    Path((p, id)): Key,
    Json(v): Json<Value>,
) -> Out {
    let pid = project(&s, &u, &p)?;
    let visibility = txt(&v, "visibility").to_owned();
    if !matches!(visibility.as_str(), "project" | "private") {
        return Err(ApiError::bad_request("Expected private or project"));
    }
    Ok(Json(
        s.db.write(move |c| {
            if c.execute(
                "UPDATE assistant_threads SET visibility=? WHERE id=? AND pid=? AND owner=?",
                params![visibility, id, pid, u.user_id],
            )? != 1
            {
                return Err(missing());
            }
            thread(c, &pid, &u.user_id, &id)
        })
        .await?,
    ))
}
async fn delete_thread(u: AuthUser, State(s): State<AppState>, Path((p, id)): Key) -> Out {
    let pid = project(&s, &u, &p)?;
    s.db.write(move |c| {
        if c.execute(
            "DELETE FROM assistant_threads WHERE id=? AND pid=? AND owner=?",
            params![id, pid, u.user_id],
        )? != 1
        {
            return Err(missing());
        }
        Ok(())
    })
    .await?;
    Ok(Json(json!({"ok":true})))
}

const TURN:&str="SELECT json_set(t.payload,'$.status',t.status,'$.response',CASE WHEN a.id IS NULL THEN json(t.response) ELSE json_set(t.response,'$.proposal',json_set(a.payload,'$.status',CASE WHEN a.status='ready' AND a.expires<?1 THEN 'expired' ELSE a.status END)) END,'$.receipt',json(r.receipt)) FROM assistant_turns t JOIN assistant_threads h ON h.id=t.thread LEFT JOIN assistant_proposals a ON a.turn=t.id LEFT JOIN assistant_usage r ON r.turn=t.id WHERE h.pid=?2 AND (h.owner=?3 OR h.visibility='project')";
fn turn(c: &Connection, pid: &str, actor: &str, id: &str) -> CoreResult<Value> {
    rows(
        c,
        &format!("{TURN} AND t.id=?4"),
        params![now_ms(), pid, actor, id],
    )?
    .pop()
    .ok_or_else(missing)
}
async fn get_thread(u: AuthUser, State(s): State<AppState>, Path((p, id)): Key) -> Out {
    let pid = project(&s, &u, &p)?;
    Ok(Json(s.db.read(|c| {
        let mut v = thread(c, &pid, &u.user_id, &id)?;
        let mut t = rows(
            c,
            &format!("{TURN} AND t.thread=?4 ORDER BY t.rowid DESC LIMIT 100"),
            params![now_ms(), pid, u.user_id, id],
        )?;
        t.reverse();
        v["turns"] = json!(t);
        Ok(v)
    })?))
}
async fn get_turn(u: AuthUser, State(s): State<AppState>, Path((p, id)): Key) -> Out {
    let pid = project(&s, &u, &p)?;
    Ok(Json(s.db.read(|c| turn(c, &pid, &u.user_id, &id))?))
}
async fn cancel(u: AuthUser, State(s): State<AppState>, Path((p, id)): Key) -> Out {
    let pid = project(&s, &u, &p)?;
    Ok(Json(s.db.write(move|c|{
 let v=turn(c,&pid,&u.user_id,&id)?;
 if v["actor"]!=u.user_id{return Err(missing())}
 if c.execute("UPDATE assistant_turns SET status='cancelled' WHERE id=? AND status='running'",[&id])?==0{return Err(CoreError::Conflict("Turn already ended".into()))}
 c.execute("UPDATE assistant_usage SET receipt=json_set(receipt,'$.outcome','outcome_uncertain') WHERE turn=?",[&id])?;
 turn(c,&pid,&u.user_id,&id)
 }).await?))
}

fn proposal(c: &Connection, pid: &str, actor: &str, id: &str) -> CoreResult<Value> {
    let tid: String = c
        .query_row(
            "SELECT turn FROM assistant_proposals WHERE id=?",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(missing)?;
    let v = turn(c, pid, actor, &tid)?;
    Ok(v["response"]["proposal"].clone())
}
async fn get_proposal(u: AuthUser, State(s): State<AppState>, Path((p, id)): Key) -> Out {
    let pid = project(&s, &u, &p)?;
    Ok(Json(s.db.read(|c| proposal(c, &pid, &u.user_id, &id))?))
}
fn require_ready(v: &Value) -> CoreResult<()> {
    if v["status"] != "ready" {
        return Err(CoreError::Conflict("Proposal expired or closed".into()));
    }
    Ok(())
}
async fn dismiss(u: AuthUser, State(s): State<AppState>, Path((p, id)): Key) -> Out {
    let pid = project(&s, &u, &p)?;
    Ok(Json(
        s.db.write(move |c| {
            let v = proposal(c, &pid, &u.user_id, &id)?;
            if v["actor"] != u.user_id {
                return Err(missing());
            }
            require_ready(&v)?;
            c.execute(
                "UPDATE assistant_proposals SET status='dismissed' WHERE id=?",
                [&id],
            )?;
            proposal(c, &pid, &u.user_id, &id)
        })
        .await?,
    ))
}

/// What a person agrees to send. The assistant reads what a question needs, so
/// one honest list covers the project instead of a new prompt per question.
fn scope_categories(scope: &Value) -> Vec<&'static str> {
    let mut cats = vec!["question", "project_structure", "brief", "lookups"];
    if scope.get("excerpt").is_some() {
        cats.push("excerpt");
    }
    cats
}

async fn get_consent(u: AuthUser, State(s): State<AppState>, Path(p): Path<String>) -> Out {
    let pid = project(&s, &u, &p)?;
    let list = s.db.read(|c| {
        rows(
            c,
            "SELECT json_object('route',route,'categories',json(categories),'created_at',created) FROM assistant_consents WHERE pid=?1 AND actor=?2",
            params![pid, u.user_id],
        )
    })?;
    Ok(Json(json!({"consents": list})))
}

async fn revoke_consent(u: AuthUser, State(s): State<AppState>, Path(p): Path<String>) -> Out {
    let pid = project(&s, &u, &p)?;
    s.db.write(move |c| {
        c.execute(
            "DELETE FROM assistant_consents WHERE pid=?1 AND actor=?2",
            params![pid, u.user_id],
        )?;
        Ok(())
    })
    .await?;
    Ok(Json(json!({"ok": true})))
}

async fn apply(
    u: AuthUser,
    State(s): State<AppState>,
    Path((p, id)): Key,
    Json(req): Json<Value>,
) -> Out {
    u.require_scope("projects:write")?;
    let pid = project(&s, &u, &p)?;
    let apps = s.apps.clone();
    let in_place = req["mode"].as_str() == Some("apply");
    let pid_copy = pid.clone();
    let result =
        s.db.write(move |c| {
            let v = proposal(c, &pid_copy, &u.user_id, &id)?;
            if v["status"] == "applied" {
                return Err(CoreError::Conflict("Proposal already applied".into()));
            }
            require_ready(&v)?;
            let branch = txt(&v, "branch");
            let base = txt(&v, "expected_head");
            if req["expected_head"] != base
                || req["digest"] != v["digest"]
                || history::graph(c, &pid_copy, Some(branch))?["head"] != base
            {
                return Err(stale());
            }
            compose::check_source(c, &pid_copy, &v["source"])?;
            let target = if in_place {
                branch
            } else {
                txt(&v, "target_branch")
            };
            if !in_place && branch == "main" {
                history::branch(c, &pid_copy, target, Some(branch), &u.user_id)?;
            }
            let mut outcome = history::edit(c, &pid_copy, target, base, &v["patch"], &u.user_id, &apps)?;
            let updated = c.execute(
                "UPDATE assistant_proposals SET status='applied' WHERE id=? AND status='ready'",
                [&id],
            )?;
            if updated != 1 {
                return Err(CoreError::Conflict("Proposal already applied".into()));
            }
            if !in_place {
                c.execute(
                    "UPDATE assistant_threads SET branch=? WHERE id=? AND pid=? AND branch=?",
                    params![target, v["thread"].as_str(), pid_copy, branch],
                )?;
            }
            outcome["ok"] = json!(true);
            outcome["branch"] = json!(target);
            outcome["applied_in_place"] = json!(in_place);
            outcome["previous_head"] = json!(base);
            if !v["run_box"].is_null() {
                outcome["run_box"] = v["run_box"].clone();
            }
            if in_place {
                let notice = if let (Some(bname), Some(disp)) = (
                    v["preview"]["old_publication"]["box"].as_str(),
                    v["preview"]["old_publication"]["display"].as_str(),
                ) {
                    format!("Change saved. {bname} still shows {disp}.")
                } else {
                    "Change saved.".into()
                };
                outcome["notice"] = json!(notice);
            }
            Ok(outcome)
        })
        .await;
    match result {
        Err(CoreError::Conflict(msg)) => Err(ApiError::new(
            StatusCode::CONFLICT,
            if msg == "proposal_stale" {
                "proposal_stale"
            } else {
                "conflict"
            },
            if msg == "proposal_stale" {
                "The base or evidence changed. Refresh the preview before applying."
            } else {
                &msg
            },
        )),
        Ok(outcome) => Ok(Json(outcome)),
        Err(e) => Err(e.into()),
    }
}

async fn refresh(u: AuthUser, State(s): State<AppState>, Path((p, id)): Key) -> Out {
    let pid = project(&s, &u, &p)?;
    let old = s.db.read(|c| {
        let v = proposal(c, &pid, &u.user_id, &id)?;
        if v["actor"] != u.user_id {
            return Err(missing());
        }
        if !matches!(txt(&v, "status"), "ready" | "expired") {
            return Err(stale());
        }
        turn(c, &pid, &u.user_id, txt(&v, "turn"))
    })?;
    if old["model"] != "offline" {
        return Err(ApiError::conflict(
            "Resubmit this model request explicitly to refresh",
        ));
    }
    ask(
        u,
        State(s),
        Path((pid, txt(&old, "thread").to_owned())),
        Json(json!({"message":old["message"],"model":"offline","selection":old["selection"]})),
    )
    .await
}

/// Clients that accept an event stream see each lookup and the text as it is
/// written. The turn finishes and is saved even if the reader goes away.
async fn converse(
    u: AuthUser,
    State(s): State<AppState>,
    Path(key): Key,
    headers: HeaderMap,
    Json(req): Json<Value>,
) -> ApiResult<Response> {
    use axum::response::sse::{Event, KeepAlive, Sse};
    if !headers
        .get("accept")
        .is_some_and(|v| v.to_str().unwrap_or("").contains("text/event-stream"))
    {
        return Ok(ask(u, State(s), Path(key), Json(req)).await?.into_response());
    }
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    tokio::spawn(async move {
        let last = match respond(u, s, key, req, Some(&tx)).await {
            Ok(Json(turn)) => json!({"type":"done","turn":turn}),
            Err(e) => json!({"type":"error","code":e.code,"message":e.message}),
        };
        let _ = tx.send(last);
    });
    let events = futures::stream::unfold(rx, |mut rx| async move {
        let v = rx.recv().await?;
        let event = Event::default().data(v.to_string());
        Some((Ok::<_, std::convert::Infallible>(event), rx))
    });
    Ok(Sse::new(events)
        .keep_alive(KeepAlive::default())
        .into_response())
}
async fn ask(
    u: AuthUser,
    State(s): State<AppState>,
    Path(key): Key,
    Json(req): Json<Value>,
) -> Out {
    respond(u, s, key, req, None).await
}

/// Validate a proposal the way applying it would, while the model can still fix it.
fn check_intent(
    desk: &lookup::Desk,
    req: &Value,
    prev: &Value,
    call: &str,
    args: &Value,
) -> Result<Value, String> {
    let words = |e: CoreError| match e {
        CoreError::Validation(m) | CoreError::Conflict(m) | CoreError::NotFound(m) => m,
        _ => "That change could not be checked.".into(),
    };
    let mut intent = changes::intent(desk, call, args).map_err(words)?;
    intent["checked"] = json!(true);
    if intent["kind"] == "clarify" {
        return Ok(intent);
    }
    if desk.past {
        return Err("The person is looking at the past, where nothing can be changed. Tell them to return to now first.".into());
    }
    let draft = settle(desk, req, prev, &intent).map_err(words)?;
    if draft["patch"].is_null() {
        return Err(txt(&draft, "text").to_owned());
    }
    desk.s
        .db
        .read(|c| {
            history::preview_edit(
                c,
                desk.pid,
                txt(desk.g, "branch"),
                txt(desk.g, "head"),
                &draft["patch"],
                &desk.s.apps,
            )
        })
        .map_err(words)?;
    Ok(intent)
}
fn settle(desk: &lookup::Desk, req: &Value, prev: &Value, intent: &Value) -> CoreResult<Value> {
    if intent["kind"] == "changes" {
        return changes::build(desk, intent);
    }
    let mut req = req.clone();
    if intent["box_id"].is_string() {
        req["selection"] = json!({"box_id":intent["box_id"]});
    }
    compose::answer(
        desk.s, desk.pid, desk.actor, desk.g, &req, prev, intent, desk.past,
    )
}

async fn respond(
    u: AuthUser,
    s: AppState,
    (p, tid): (String, String),
    req: Value,
    live: Option<&tokio::sync::mpsc::UnboundedSender<Value>>,
) -> Out {
    let pid = project(&s, &u, &p)?;
    let actor = u.user_id;
    if txt(&req, "message").trim().is_empty() || req.to_string().len() > 24576 {
        return Err(ApiError::bad_request("Use a short question up to 24 KiB"));
    }
    let id = new_ulid();
    let (thread_doc,g,prev,turns)=s.db.read(|c|{
 let doc=thread(c,&pid,&actor,&tid)?;
 let at=req["at"].as_str().filter(|s|*s!="live").unwrap_or(txt(&doc,"branch"));
 let g=auto_core::moment::graph(c,&pid,Some(at),req["time"].as_str())?;
 let prior=rows(c,"SELECT json_set(payload,'$.context',json_extract(response,'$.context'),'$.answer',json_extract(response,'$.text')) FROM assistant_turns WHERE thread=? ORDER BY rowid DESC LIMIT 1",[&tid])?.pop().unwrap_or_default();
 let mut turns=rows(c,&format!("{TURN} AND t.thread=?4 ORDER BY t.rowid DESC LIMIT 20"),params![now_ms(),pid,actor,tid])?;
 turns.reverse();
 Ok((doc,g,prior,turns))
 })?;
    let route = provider::Request::new(&s, &pid, &actor, &req, &prev, &g, &turns)?;
    let model = txt(&route.profile, "key").to_owned();
    let manual = req["kind"] == "human";
    if route.remote && !manual {
        let categories = scope_categories(&route.scope);
        let token = sha256_hex(
            json!([
                pid,
                actor,
                tid,
                prev["id"],
                route.scope,
                route.policy,
                route.profile,
                g["cursor"]
            ])
            .to_string()
            .as_bytes(),
        );
        let route_key = txt(&route.profile, "key").to_owned();
        let consented = s.db.read(|c| {
            let row: Option<String> = c
                .query_row(
                    "SELECT categories FROM assistant_consents WHERE pid=?1 AND actor=?2 AND route=?3",
                    params![pid, actor, route_key],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(raw) = row {
                let approved: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
                Ok(categories.iter().all(|cat| approved.iter().any(|a| a == cat)))
            } else {
                Ok(false)
            }
        })?;
        let confirmed_once = req["confirm_egress"] == true && req["egress_digest"] == token;
        if !consented && !confirmed_once {
            return Ok(Json(json!({
                "status": "confirmation_required",
                "route": route.profile,
                "scope": route.scope,
                "categories": categories,
                "egress_digest": token,
                "response": {
                    "kind": "open_action",
                    "text": "Review the destination and data categories before sending."
                }
            })));
        }
        if confirmed_once && req["allow_for_project"] == true {
            let (p_c, a_c, r_c, cats_json) = (
                pid.clone(),
                actor.clone(),
                route_key,
                json!(categories).to_string(),
            );
            s.db.write(move |c| {
                c.execute(
                    "INSERT OR REPLACE INTO assistant_consents(pid,actor,route,categories,created) VALUES(?1,?2,?3,?4,?5)",
                    params![p_c, a_c, r_c, cats_json, now_ms()],
                )?;
                Ok(())
            })
            .await?;
        }
    }
    let start = now_ms();
    let payload = json!({"id":id,"thread":tid,"actor":actor,"parent":prev["id"],"model":if manual{"human"}else{&model},"message":req["message"],"selection":req["selection"],"time":g["time"],"at":g["cursor"],"branch":g["branch"],"created_at":start});
    let receipt = json!({"id":id,"route":route.profile,"scope_hash":sha256_hex(route.scope.to_string().as_bytes()),"outcome":"dispatched","created_at":start,"template_version":1,"at":g["cursor"]});
    let (p1, t1, a1, i1) = (pid.clone(), tid.clone(), actor.clone(), id.clone());
    let result=s.db.write(move|c|{
 thread(c,&p1,&a1,&t1)?;
 if route.remote && !manual{
 let latest:Option<String>=c.query_row("SELECT id FROM assistant_turns WHERE thread=? ORDER BY rowid DESC LIMIT 1",[&t1],|r|r.get(0)).optional()?;
 if latest.as_deref()!=payload["parent"].as_str(){return Err(CoreError::Conflict("Conversation changed. Review the request again.".into()))}
 }
 c.execute("INSERT INTO assistant_turns(id,thread,actor,created,status,payload) VALUES(?,?,?,?,'running',?)",params![i1,t1,a1,start,payload.to_string()])?;
 if !manual{
 route.check_budget(c,&p1)?;
 c.execute("INSERT INTO assistant_usage VALUES(?,?,?,?,?,?,?)",params![i1,p1,a1,start,txt(&route.profile,"key"),receipt.to_string(),route.budget])?;
 }
 Ok(route)
 }).await;
    let route = match result {
        Err(CoreError::QueueFull(_)) => {
            return Err(ApiError::new(
                StatusCode::PAYMENT_REQUIRED,
                "model_budget",
                "Daily model allowance reached",
            ))
        }
        _ => result?,
    };
    if let Some(tx) = live {
        let _ = tx.send(json!({"type":"turn","id":id,"thread":tid}));
    }
    let past = req["at"]
        .as_str()
        .is_some_and(|v| v != "live" && v != thread_doc["branch"]);
    let desk = lookup::Desk {
        s: &s,
        pid: &pid,
        actor: &actor,
        g: &g,
        past,
    };
    let (intent, usage, outcome) = if manual {
        (
            json!({"kind":"human","text":"Message recorded."}),
            Value::Null,
            "recorded",
        )
    } else if model == "offline" {
        (Value::Null, Value::Null, "local")
    } else {
        // Stop awaiting the provider when a separate client closes this turn.
        let generate = route.generate(&desk, &req, &prev, live);
        tokio::pin!(generate);
        loop {
            tokio::select! {
            r=&mut generate=>break match r{
            Ok((v,m))=>(v,m,"complete"),
            Err(e)=>(json!({"kind":"unsupported","text":e}),Value::Null,if route.remote{"outcome_uncertain"}else{"failed"})
            },
            _=tokio::time::sleep(std::time::Duration::from_millis(250))=>{
            let open=s.db.read(|c|Ok(turn(c,&pid,&actor,&id)?["status"]=="running"))?;
            if !open{return Ok(Json(s.db.read(|c|turn(c,&pid,&actor,&id))?))}
            }
            }
        }
    };
    let computed = if matches!(
        txt(&intent, "kind"),
        "human" | "answer" | "clarify" | "unsupported"
    ) {
        Ok(intent.clone())
    } else {
        settle(&desk, &req, &prev, &intent)
    };
    let mut status = if matches!(outcome, "failed" | "outcome_uncertain") {
        "failed"
    } else {
        "completed"
    };
    let mut response=computed.unwrap_or_else(|e|{
 status="failed";json!({"kind":"unsupported","text":match e{ CoreError::Validation(msg)=>msg,_=>"Recorded evidence unavailable.".into() }})
 });
    if intent["looked_at"].is_array() {
        response["looked_at"] = intent["looked_at"].clone();
    }
    if txt(&intent, "kind") == "brief"
        && intent["checked"] != true
        && !txt(&req, "message").to_ascii_lowercase().contains("brief")
    {
        response = json!({"kind":"answer","text":intent["text"]});
    }
    if let Some(boxes) = g["boxes"].as_array() {
        response["evidence"] = json!(boxes
            .iter()
            .take(32)
            .map(|b| json!({"name":b["name"],"box_id":b["id"]}))
            .collect::<Vec<_>>());
    }
    if response.get("patch").is_some() && past {
        response =
            json!({"kind":"open_action","text":"Branch from this historical point to edit it."})
    }
    if let Some(patch) = response.get("patch") {
        let valid = s.db.read(|c| {
            history::preview_edit(c, &pid, txt(&g, "branch"), txt(&g, "head"), patch, &s.apps)
        });
        if let Err(e) = valid {
            status = "failed";
            response = json!({"kind":"unsupported","text":match e{CoreError::Validation(msg)=>msg,CoreError::Conflict(_)=>"The project changed. Inspect the latest revision before proposing an edit.".into(),_=>"Could not validate this edit.".into()}});
        }
    }
    let hash = sha256_hex(response.to_string().as_bytes());
    Ok(Json(s.db.write(move|c|{
 let current=turn(c,&pid,&actor,&id)?;
 if current["status"]!="running"{return Ok(current)}
 if let Some(patch)=response.as_object_mut().and_then(|o|o.remove("patch")){
 let key=new_ulid();
 let branch=txt(&g,"branch");
 let target=if branch=="main"{format!("draft-{}",key[16..].to_lowercase())}else{branch.to_owned()};
 let expires=now_ms()+86_400_000;
 let mut prop=json!({"id":key,"actor":actor,"thread":tid,"turn":id,"title":response["title"],"expected_head":g["head"],"branch":branch,"target_branch":target,"at":g["cursor"],"source":response["source"],"patch":patch,"preview":response["preview"],"overlay":response["overlay"],"run_box":response["run_box"],"expires_at":expires,"required_scope":"projects:write"});
 prop["digest"]=json!(sha256_hex(prop.to_string().as_bytes()));
 c.execute("INSERT INTO assistant_proposals VALUES(?,?,?,'ready',?)",params![key,id,prop.to_string(),expires])?;
 }
 c.execute("UPDATE assistant_turns SET response=?,status=? WHERE id=?",params![response.to_string(),status,id])?;
 // Swap the admission estimate for what the provider counted.
 if let (Some(a),Some(b))=(usage["input_tokens"].as_i64(),usage["output_tokens"].as_i64()){c.execute("UPDATE assistant_usage SET reserved=max(1,?) WHERE turn=?",params![a+b,id])?;}
 c.execute("UPDATE assistant_usage SET receipt=json_set(receipt,'$.outcome',?,'$.usage',json(?),'$.duration_ms',?,'$.validation',?,'$.output_digest',?) WHERE turn=?",params![outcome,usage.to_string(),(now_ms()-start).max(0),status,hash,id])?;
 turn(c,&pid,&actor,&id)
 }).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn user(name: &str) -> AuthUser {
        AuthUser {
            username: name.into(),
            user_id: name.into(),
            role: "admin".into(),
            projects: None,
            via_api_token: false,
            csrf_token: None,
            scopes: vec![],
        }
    }
    #[tokio::test]
    async fn private_conversation_apply_and_conflicts() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = auto_core::CoreConfig {
            data_dir: tmp.path().to_path_buf(),
            http_allowlist: vec!["127.0.0.1".into()],
            ..Default::default()
        };
        let db = crate::open_db(&cfg).unwrap();
        let fs = crate::open_fs(&cfg).unwrap();
        let store = fs.clone();
        let p = db
            .write(move |c| super::super::samples::create(c, &store, "NYC", "lease-offers"))
            .await
            .unwrap();
        let vault = crate::open_vault(&cfg).unwrap();
        let apps = auto_apps::build_app_registry();
        let engine = auto_core::engine::Engine::new(
            cfg.clone(),
            db.clone(),
            fs.clone(),
            vault.clone(),
            apps.clone(),
        );
        let s = State(AppState {
            config: cfg,
            db: db.clone(),
            fs_store: fs,
            vault,
            apps,
            engine,
            ws_hub: crate::ws::WsHub::new(),
            no_auth_local: false,
            headless: true,
            loopback: true,
            started_at: std::time::Instant::now(),
        });
        let owner = user("test");
        let thread = create_thread(
            owner.clone(),
            s.clone(),
            Path(p.id.clone()),
            Json(json!({})),
        )
        .await
        .unwrap()
        .0;
        let key = Path((p.id.clone(), txt(&thread, "id").to_owned()));
        assert!(get_thread(user("other"), s.clone(), Path(key.clone()))
            .await
            .is_err());
        let send = |message: &str| {
            ask(
                owner.clone(),
                s.clone(),
                Path(key.clone()),
                Json(json!({"message":message,"model":"offline"})),
            )
        };
        let first = send("Prepare New York leases").await.unwrap().0;
        assert_eq!(first["response"]["kind"], "clarify");
        let second = send("The state").await.unwrap().0;
        assert_eq!(
            second["response"]["included"],
            json!(["1", "2", "3"]),
            "{second}"
        );
        let prop = second["response"]["proposal"].clone();
        assert_eq!(prop["status"], "ready");
        let check = send("What if we only included QX60?").await.unwrap().0;
        assert_eq!(check["response"]["included"], json!(["1"]));
        let change = |doc: &Value| {
            apply(
                owner.clone(),
                s.clone(),
                Path((p.id.clone(), txt(doc, "id").to_owned())),
                Json(json!({"expected_head":doc["expected_head"],"digest":doc["digest"]})),
            )
        };
        let applied = change(&prop).await.unwrap().0;
        assert_ne!(applied["branch"], "main");
        assert!(change(&prop).await.is_err());
        let regional = send("Group by region, show expiring offers")
            .await
            .unwrap()
            .0;
        let view = &regional["response"]["proposal"];
        let views = view["patch"]["views"].as_object().expect("view patch");
        let def = &views.values().next().unwrap()["definition"];
        assert_eq!(def["items"][0]["field"], "market");
        assert_eq!(def["items"][3]["action"], "review");
        let _ = change(view).await.unwrap();
        let a = send("Brief: first").await.unwrap().0;
        let b = send("Brief: second").await.unwrap().0;
        assert!(change(&a["response"]["proposal"]).await.is_ok());
        assert_eq!(
            change(&b["response"]["proposal"]).await.unwrap_err().code,
            "proposal_stale"
        );
        let _ = share(
            owner.clone(),
            s.clone(),
            Path(key.clone()),
            Json(json!({"visibility":"project"})),
        )
        .await
        .unwrap();
        assert_eq!(
            get_thread(user("other"), s.clone(), Path(key.clone()))
                .await
                .unwrap()
                .0["turns"]
                .as_array()
                .unwrap()
                .len(),
            6
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let routes=Router::new().route("/v1/chat/completions",post(|Json(v):Json<Value>|async move{
        assert_eq!(v["model"], "accepted");
        assert_eq!(v["stream"],true);
        assert_eq!(v["messages"].as_array().unwrap().last().unwrap()["content"],"help");
        Json(json!({"model":"accepted","choices":[{"finish_reason":"stop","message":{"content":r#"{"kind":"brief","text":"Proposed decision."}"#}}],"usage":{"completion_tokens":123}}))
        }));
        let mock = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        let policy = json!({"routes":["custom"],"endpoint":format!("http://{addr}/v1"),"custom_model":"accepted","daily_requests":1});
        let _ = provider::configure(owner.clone(), s.clone(), Path(p.id.clone()), Json(policy))
            .await
            .unwrap();
        let custom = |message: &str, token: &Value| {
            ask(
                owner.clone(),
                s.clone(),
                Path(key.clone()),
                Json(
                    json!({"model":"custom","message":message,"confirm_egress":true,"egress_digest":token}),
                ),
            )
        };
        let first = custom("help", &Value::Null).await.unwrap().0;
        assert_eq!(first["status"], "confirmation_required");
        let token = &first["egress_digest"];
        let second = custom("changed", token).await.unwrap().0;
        assert_eq!(second["status"], "confirmation_required");
        let valid = custom("help", token).await.unwrap().0;
        assert_eq!(valid["receipt"]["usage"]["output_tokens"], 123, "{valid}");
        assert_eq!(valid["response"]["kind"], "answer");
        assert!(valid["response"].get("proposal").is_none());
        let next = custom("help", token).await.unwrap().0;
        assert_eq!(next["status"], "confirmation_required");
        assert_eq!(
            custom("help", &next["egress_digest"])
                .await
                .unwrap_err()
                .code,
            "model_budget"
        );
        mock.abort();
        let _ = delete_thread(owner, s, key).await.unwrap();
        assert_eq!(
            db.read(|c| Ok(
                c.query_row("SELECT count(*) FROM assistant_turns", [], |r| r
                    .get::<_, i64>(0))?
            ))
            .unwrap(),
            0
        );
        db.shutdown();
    }

    async fn wait_run(engine: &std::sync::Arc<auto_core::engine::Engine>, db: &auto_core::db::Database, box_id: &str) -> String {
        let accepted = engine
            .run_box(auto_core::engine::RunRequest {
                box_id: box_id.into(),
                actor_user_id: Some("test".into()),
                idempotency_key: None,
                expected_config_rev: None,
                cause: auto_core::model::TriggerCause::Manual,
                form_payload: None,
            })
            .await
            .unwrap();
        let eid = accepted.execution_id;
        for _ in 0..100 {
            let st: String = db
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT state FROM executions WHERE id=?",
                        [&eid],
                        |r| r.get(0),
                    )?)
                })
                .unwrap();
            if matches!(st.as_str(), "succeeded" | "failed" | "cancelled") {
                return st;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        panic!("execution {eid} timed out");
    }

    async fn wait_settled(db: &auto_core::db::Database, pid: &str) {
        for _ in 0..120 {
            let active: i64 = db
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT COUNT(*) FROM executions WHERE project_id=? AND state IN ('queued','running','waiting_input')",
                        [pid],
                        |r| r.get(0),
                    )?)
                })
                .unwrap();
            if active == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                let again: i64 = db
                    .read(|c| {
                        Ok(c.query_row(
                            "SELECT COUNT(*) FROM executions WHERE project_id=? AND state IN ('queued','running','waiting_input')",
                            [pid],
                            |r| r.get(0),
                        )?)
                    })
                    .unwrap();
                if again == 0 {
                    return;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        panic!("project executions did not settle");
    }

    fn slot_bytes(db: &auto_core::db::Database, fs: &auto_core::fs_store::FileStore, pid: &str, slot: &str) -> Vec<u8> {
        let rel: String = db
            .read(|c| {
                let slots_json: String = c.query_row(
                    "SELECT slots_json FROM capabilities WHERE project_id=? AND kind LIKE 'publish_%' AND revoked_at IS NULL ORDER BY created_at DESC LIMIT 1",
                    [pid],
                    |r| r.get(0),
                )?;
                let slots: Value = serde_json::from_str(&slots_json)?;
                let fid = slots[slot]["file_id"].as_str().unwrap().to_owned();
                Ok(queries::get_file_record(c, &fid)?.unwrap().rel_path)
            })
            .unwrap();
        std::fs::read(fs.resolve_rel(&rel)).unwrap()
    }

    #[tokio::test]
    async fn river_levels_insert_transform_journey_and_guards() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = auto_core::CoreConfig {
            data_dir: tmp.path().to_path_buf(),
            http_allowlist: vec!["127.0.0.1".into()],
            ..Default::default()
        };
        let db = crate::open_db(&cfg).unwrap();
        let fs = crate::open_fs(&cfg).unwrap();
        let store = fs.clone();
        let p = db
            .write(move |c| super::super::samples::create(c, &store, "River levels", "river-levels"))
            .await
            .unwrap();
        let vault = crate::open_vault(&cfg).unwrap();
        let apps = auto_apps::build_app_registry();
        let engine = auto_core::engine::Engine::new(
            cfg.clone(),
            db.clone(),
            fs.clone(),
            vault.clone(),
            apps.clone(),
        );
        let s = State(AppState {
            config: cfg,
            db: db.clone(),
            fs_store: fs.clone(),
            vault,
            apps,
            engine: engine.clone(),
            ws_hub: crate::ws::WsHub::new(),
            no_auth_local: false,
            headless: true,
            loopback: true,
            started_at: std::time::Instant::now(),
        });

        // 1. Load Stations and first Gauge reading -> verify 0.92 m publication.
        let boxes = db.read(|c| queries::list_boxes(c, &p.id)).unwrap();
        let stations_id = boxes.iter().find(|b| b.name == "Stations").unwrap().id.clone();
        let gauge_id = boxes.iter().find(|b| b.name == "Gauge readings").unwrap().id.clone();
        assert_eq!(wait_run(&engine, &db, &stations_id).await, "succeeded");
        wait_settled(&db, &p.id).await;
        assert_eq!(wait_run(&engine, &db, &gauge_id).await, "succeeded");
        wait_settled(&db, &p.id).await;

        let initial_pub = slot_bytes(&db, &fs, &p.id, "river.json");
        let initial_json: Value = serde_json::from_slice(&initial_pub).unwrap();
        assert_eq!(initial_json[1]["name"], "Mill Bridge");
        assert_eq!(initial_json[1]["m"], 0.92);

        // 2. Stub external provider boundary and inspect context sent to stub.
        let captured = std::sync::Arc::new(parking_lot::Mutex::new(Vec::<Value>::new()));
        let cap_clone = captured.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let routes = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(v): Json<Value>| {
                let cap = cap_clone.clone();
                async move {
                    let user_msg: Value =
                        serde_json::from_str(v["messages"][1]["content"].as_str().unwrap()).unwrap();
                    cap.lock().push(user_msg.clone());
                    let handle = user_msg["connections"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|c| c["from"] == "Convert" && c["to"] == "River feed")
                        .unwrap()["handle"]
                        .as_str()
                        .unwrap()
                        .to_owned();
                    let reply = json!({
                        "kind": "insert_transform",
                        "text": "Insert Convert to feet between Convert and River feed.",
                        "connection": handle,
                        "name": "Convert to feet",
                        "expression": "[.[] | {name, ft: (if .m == null then null else (.m / 0.3048) end)}]",
                        "display_field": "ft",
                        "display_unit": "ft"
                    });
                    Json(json!({
                        "model": "stub-model",
                        "choices": [{"finish_reason": "stop", "message": {"content": reply.to_string()}}],
                        "usage": {"prompt_tokens": 200, "completion_tokens": 80}
                    }))
                }
            }),
        );
        let mock = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        let owner = user("test");
        let policy = json!({"routes":["custom"],"endpoint":format!("http://{addr}/v1"),"custom_model":"stub-model","daily_requests":10});
        let _ = provider::configure(owner.clone(), s.clone(), Path(p.id.clone()), Json(policy))
            .await
            .unwrap();
        let thread = create_thread(owner.clone(), s.clone(), Path(p.id.clone()), Json(json!({})))
            .await
            .unwrap()
            .0;
        let key = Path((p.id.clone(), txt(&thread, "id").to_owned()));
        let prompt = "can you add a step after the conversion to metres, to convert it to ft before publishing";

        // First call requests consent with bounded categories.
        let gate = ask(
            owner.clone(),
            s.clone(),
            Path(key.clone()),
            Json(json!({"model":"custom","message":prompt})),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(gate["status"], "confirmation_required");
        assert!(gate["categories"].as_array().unwrap().iter().any(|c| c == "project_structure"));

        // Confirm with allow_for_project -> stub receives context with handles and file_schema.
        let turn_res = ask(
            owner.clone(),
            s.clone(),
            Path(key.clone()),
            Json(json!({
                "model": "custom",
                "message": prompt,
                "confirm_egress": true,
                "egress_digest": gate["egress_digest"],
                "allow_for_project": true
            })),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(turn_res["status"], "completed", "{turn_res}");

        let sent = captured.lock().last().unwrap().clone();
        assert!(sent["connections"].as_array().unwrap().iter().any(|c| {
            c["from"] == "Convert" && c["to"] == "River feed" && c["alias"] == "result" && c["filename_filter"] == "levels.json"
        }));
        let convert_tool = sent["tools"].as_array().unwrap().iter().find(|t| t["name"] == "Convert").unwrap();
        assert!(convert_tool["file_schema"].as_array().unwrap()[0]["fields"]["m"] == "number");

        let prop = turn_res["response"]["proposal"].clone();
        assert_eq!(prop["status"], "ready");
        assert_eq!(prop["preview"]["verified"], true);
        assert_eq!(prop["preview"]["example"], "Mill Bridge · 0.92 m → 3.02 ft");
        assert!(prop["preview"]["affected_files"].as_array().unwrap().iter().any(|f| f == "river.json"));
        assert!(!prop["preview"]["breaking_changes"].as_array().unwrap().is_empty());

        // Viewer cannot apply.
        let viewer = AuthUser {
            username: "viewer".into(),
            user_id: "viewer".into(),
            role: "viewer".into(),
            projects: None,
            via_api_token: false,
            csrf_token: None,
            scopes: vec!["projects:read".into()],
        };
        assert!(apply(
            viewer,
            s.clone(),
            Path((p.id.clone(), txt(&prop, "id").to_owned())),
            Json(json!({"expected_head": prop["expected_head"], "digest": prop["digest"], "mode": "apply"})),
        )
        .await
        .is_err());

        // 3. Apply in place on main -> stays on main, preserves old publication, duplicate click rejected.
        let applied = apply(
            owner.clone(),
            s.clone(),
            Path((p.id.clone(), txt(&prop, "id").to_owned())),
            Json(json!({"expected_head": prop["expected_head"], "digest": prop["digest"], "mode": "apply"})),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(applied["branch"], "main");
        assert_eq!(applied["applied_in_place"], true);
        assert_eq!(applied["notice"], "Change saved. River feed still shows 0.92 m.");
        assert_eq!(slot_bytes(&db, &fs, &p.id, "river.json"), initial_pub);

        // Duplicate apply click cannot add a second tool.
        assert!(apply(
            owner.clone(),
            s.clone(),
            Path((p.id.clone(), txt(&prop, "id").to_owned())),
            Json(json!({"expected_head": prop["expected_head"], "digest": prop["digest"], "mode": "apply"})),
        )
        .await
        .is_err());

        // Verify graph structure: Convert -> Convert to feet -> River feed, no bypass, local placement.
        let boxes_after = db.read(|c| queries::list_boxes(c, &p.id)).unwrap();
        let edges_after = db.read(|c| queries::list_edges(c, &p.id)).unwrap();
        let convert_b = boxes_after.iter().find(|b| b.name == "Convert").unwrap();
        let feet_b = boxes_after.iter().find(|b| b.name == "Convert to feet").unwrap();
        let feed_b = boxes_after.iter().find(|b| b.name == "River feed").unwrap();
        assert!(convert_b.pos_x < feet_b.pos_x && feet_b.pos_x < feed_b.pos_x);
        assert!(!edges_after.iter().any(|e| e.source_box_id == convert_b.id && e.dest_box_id == feed_b.id));
        assert!(edges_after.iter().any(|e| e.source_box_id == convert_b.id && e.dest_box_id == feet_b.id));
        assert!(edges_after.iter().any(|e| e.source_box_id == feet_b.id && e.dest_box_id == feed_b.id && e.alias == "result"));

        // 4. Deliberately run Convert to feet -> River feed publishes 3.02 ft (full precision in file).
        assert_eq!(wait_run(&engine, &db, &feet_b.id).await, "succeeded");
        wait_settled(&db, &p.id).await;
        let ft_pub = slot_bytes(&db, &fs, &p.id, "river.json");
        let ft_json: Value = serde_json::from_slice(&ft_pub).unwrap();
        assert_eq!(ft_json.as_array().unwrap().len(), 2);
        assert_eq!(ft_json[0]["name"], "North Weir");
        assert_eq!(ft_json[1]["name"], "Mill Bridge");
        assert!(ft_json[1].get("m").is_none());
        let mb_ft = ft_json[1]["ft"].as_f64().unwrap();
        assert!((mb_ft - (0.92 / 0.3048)).abs() < 1e-9);
        assert_eq!(format!("{mb_ft:.2}"), "3.02");

        // 5. Next "offline" fixture fails Convert and preserves river.json byte-for-byte.
        assert_eq!(wait_run(&engine, &db, &gauge_id).await, "succeeded");
        wait_settled(&db, &p.id).await;
        assert_eq!(slot_bytes(&db, &fs, &p.id, "river.json"), ft_pub);

        // 6. Third reading (96 cm) updates river.json to 3.15 ft.
        assert_eq!(wait_run(&engine, &db, &gauge_id).await, "succeeded");
        wait_settled(&db, &p.id).await;
        let third_json: Value = serde_json::from_slice(&slot_bytes(&db, &fs, &p.id, "river.json")).unwrap();
        let mb_third = third_json[1]["ft"].as_f64().unwrap();
        assert!((mb_third - (0.96 / 0.3048)).abs() < 1e-9);
        assert_eq!(format!("{mb_third:.2}"), "3.15");

        // 7. "What changed?" gives a grounded answer.
        let wc = ask(
            owner.clone(),
            s.clone(),
            Path(key.clone()),
            Json(json!({"model":"offline","message":"What changed?"})),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(wc["response"]["kind"], "answer");
        assert!(!txt(&wc["response"], "text").is_empty());

        // 8. Revoke project consent -> next remote request prompts again.
        let _ = revoke_consent(owner.clone(), s.clone(), Path(p.id.clone()))
            .await
            .unwrap();
        let gate2 = ask(
            owner.clone(),
            s.clone(),
            Path(key.clone()),
            Json(json!({"model":"custom","message":"check again"})),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(gate2["status"], "confirmation_required");

        mock.abort();
        db.shutdown();
    }

    #[tokio::test]
    async fn insert_transform_rejects_review_bypass_matching_and_bad_preview() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = auto_core::CoreConfig {
            data_dir: tmp.path().to_path_buf(),
            ..Default::default()
        };
        let db = crate::open_db(&cfg).unwrap();
        let fs = crate::open_fs(&cfg).unwrap();
        let vault = crate::open_vault(&cfg).unwrap();
        let apps = auto_apps::build_app_registry();
        let engine = auto_core::engine::Engine::new(
            cfg.clone(),
            db.clone(),
            fs.clone(),
            vault.clone(),
            apps.clone(),
        );
        let s = AppState {
            config: cfg,
            db: db.clone(),
            fs_store: fs.clone(),
            vault,
            apps,
            engine,
            ws_hub: crate::ws::WsHub::new(),
            no_auth_local: false,
            headless: true,
            loopback: true,
            started_at: std::time::Instant::now(),
        };

        // 1. Review bypass rejected on lease-offers (Review -> Publish approved file).
        let store = fs.clone();
        let lease_p = db
            .write(move |c| super::super::samples::create(c, &store, "Lease test", "lease-offers"))
            .await
            .unwrap();
        let g = db.read(|c| auto_core::moment::graph(c, &lease_p.id, None, None)).unwrap();
        let review_id = g["boxes"].as_array().unwrap().iter().find(|b| b["name"] == "Review").unwrap()["id"].as_str().unwrap();
        let review_handle = provider::connection_handles(&g)
            .into_iter()
            .find(|(_, e)| e["source_box_id"] == review_id)
            .unwrap()
            .0;
        let bypass_err = compose::answer(
            &s,
            &lease_p.id,
            "test",
            &g,
            &json!({"message":"insert after review"}),
            &Value::Null,
            &json!({"kind":"insert_transform","text":"after review","connection":review_handle,"name":"Sneaky","expression":"."}),
            false,
        );
        assert!(bypass_err.is_err(), "inserting after review must be rejected");

        // 2. Keyed matching semantics rejected on inventory-check.
        let store2 = fs.clone();
        let inv_p = db
            .write(move |c| super::super::samples::create(c, &store2, "Inventory test", "inventory-check"))
            .await
            .unwrap();
        let gi = db.read(|c| auto_core::moment::graph(c, &inv_p.id, None, None)).unwrap();
        let disc_id = gi["boxes"].as_array().unwrap().iter().find(|b| b["name"] == "Discrepancies").unwrap()["id"].as_str().unwrap();
        let match_handle = provider::connection_handles(&gi)
            .into_iter()
            .find(|(_, e)| e["dest_box_id"] == disc_id)
            .unwrap()
            .0;
        let match_err = compose::answer(
            &s,
            &inv_p.id,
            "test",
            &gi,
            &json!({"message":"insert on matching"}),
            &Value::Null,
            &json!({"kind":"insert_transform","text":"on matching","connection":match_handle,"name":"Bad","expression":"."}),
            false,
        );
        assert!(match_err.is_err(), "matching semantics must be rejected");

        // 3. Generic renamed project with different file works cleanly.
        let custom_p = db
            .write(|c| {
                let p = queries::create_project(c, "Depot Pricing", "depot-pricing", None)?;
                let (src, _) = queries::create_box(
                    c,
                    &p.id,
                    "Prices",
                    "asset_table",
                    1,
                    &json!({"rows":[]}),
                    0.,
                    0.,
                    auto_core::model::FanInPolicy::Fifo,
                )?;
                let (dst, _) = queries::create_box(
                    c,
                    &p.id,
                    "Storefront",
                    "publish_files",
                    1,
                    &json!({"mode":"stable","slots":[{"slot_name":"catalog.json","source_filter":"prices.json"}],"require_review":false,"display":{"row_key":"sku","row_id":"A1","field":"usd","label":"Item A1"}}),
                    320.,
                    0.,
                    auto_core::model::FanInPolicy::Fifo,
                )?;
                queries::create_edge(
                    c,
                    &p.id,
                    &src.id,
                    "out",
                    &dst.id,
                    "in",
                    auto_core::model::EdgeKind::Data,
                    Some("result"),
                    Some("prices.json"),
                    None,
                )?;
                Ok(p)
            })
            .await
            .unwrap();
        let gc = db.read(|c| auto_core::moment::graph(c, &custom_p.id, None, None)).unwrap();
        let h = provider::connection_handles(&gc)[0].0.clone();
        let generic = compose::answer(
            &s,
            &custom_p.id,
            "test",
            &gc,
            &json!({"message":"convert usd to eur"}),
            &Value::Null,
            &json!({"kind":"insert_transform","text":"Convert USD to EUR","connection":h,"name":"To EUR","expression":"[.[] | {sku, eur: (.usd * 0.92)}]","display_field":"eur","display_unit":"EUR"}),
            false,
        )
        .unwrap();
        assert_eq!(generic["kind"], "propose");
        assert_eq!(generic["preview"]["missing_evidence"], true);
        assert!(generic["patch"]["edges"].as_object().unwrap().len() == 3);

        db.shutdown();
    }

    #[tokio::test]
    async fn discard_concurrent_edit_draft_and_history_inspection() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = auto_core::CoreConfig {
            data_dir: tmp.path().to_path_buf(),
            http_allowlist: vec!["127.0.0.1".into()],
            ..Default::default()
        };
        let db = crate::open_db(&cfg).unwrap();
        let fs = crate::open_fs(&cfg).unwrap();
        let store = fs.clone();
        let p = db
            .write(move |c| super::super::samples::create(c, &store, "River levels", "river-levels"))
            .await
            .unwrap();
        let vault = crate::open_vault(&cfg).unwrap();
        let apps = auto_apps::build_app_registry();
        let engine = auto_core::engine::Engine::new(
            cfg.clone(),
            db.clone(),
            fs.clone(),
            vault.clone(),
            apps.clone(),
        );
        let s = State(AppState {
            config: cfg,
            db: db.clone(),
            fs_store: fs.clone(),
            vault,
            apps: apps.clone(),
            engine,
            ws_hub: crate::ws::WsHub::new(),
            no_auth_local: false,
            headless: true,
            loopback: true,
            started_at: std::time::Instant::now(),
        });

        let before_g = db.read(|c| auto_core::moment::graph(c, &p.id, None, None)).unwrap();
        let before_head = before_g["at"].as_str().unwrap().to_string();
        let before_boxes = db.read(|c| queries::list_boxes(c, &p.id)).unwrap().len();

        let owner = user("test");
        let thread = create_thread(owner.clone(), s.clone(), Path(p.id.clone()), Json(json!({})))
            .await
            .unwrap()
            .0;
        let tid = txt(&thread, "id").to_string();
        let key = Path((p.id.clone(), tid.clone()));

        // Ordinary question changes no project content.
        let q = ask(
            owner.clone(),
            s.clone(),
            Path(key.clone()),
            Json(json!({"model":"offline","message":"How does this project work?"})),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(q["response"]["kind"], "answer");
        assert_eq!(db.read(|c| queries::list_boxes(c, &p.id)).unwrap().len(), before_boxes);

        // Stub model returning insert_transform for Convert -> River feed.
        let convert_id = before_g["boxes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["name"] == "Convert")
            .unwrap()["id"]
            .as_str()
            .unwrap();
        let feed_id = before_g["boxes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["name"] == "River feed")
            .unwrap()["id"]
            .as_str()
            .unwrap();
        let handle = provider::connection_handles(&before_g)
            .into_iter()
            .find(|(_, v)| v["source_box_id"] == convert_id && v["dest_box_id"] == feed_id)
            .unwrap()
            .0;
        let reply = json!({
            "kind": "insert_transform",
            "text": "Insert feet step.",
            "connection": handle,
            "name": "Convert to feet",
            "expression": "[.[] | {id, name, ft: (.m / 0.3048)}]",
            "display_field": "ft",
            "display_unit": "ft"
        })
        .to_string();
        let routes = Router::new().route(
            "/v1/chat/completions",
            post(move || {
                let r = reply.clone();
                async move {
                    Json(json!({
                        "model": "stub-model",
                        "choices": [{"finish_reason": "stop", "message": {"content": r}}]
                    }))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mock = tokio::spawn(async move {
            let _ = axum::serve(listener, routes).await;
        });
        let policy = json!({"routes":["custom"],"endpoint":format!("http://{addr}/v1"),"custom_model":"stub-model","daily_requests":10});
        let _ = provider::configure(owner.clone(), s.clone(), Path(p.id.clone()), Json(policy))
            .await
            .unwrap();

        // Grant project consent once via confirmation flow.
        let gate = ask(
            owner.clone(),
            s.clone(),
            Path(key.clone()),
            Json(json!({"model":"custom","message":"add ft"})),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(gate["status"], "confirmation_required");

        // 1. Discard leaves project untouched.
        let a1 = ask(
            owner.clone(),
            s.clone(),
            Path(key.clone()),
            Json(json!({
                "model": "custom",
                "message": "add ft",
                "confirm_egress": true,
                "egress_digest": gate["egress_digest"],
                "allow_for_project": true
            })),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(a1["status"], "completed", "{a1}");
        let pid1 = txt(&a1["response"]["proposal"], "id").to_string();
        assert!(!pid1.is_empty(), "{a1}");
        let disc = dismiss(owner.clone(), s.clone(), Path((p.id.clone(), pid1)))
            .await
            .unwrap()
            .0;
        assert_eq!(disc["status"], "dismissed");
        assert_eq!(db.read(|c| queries::list_boxes(c, &p.id)).unwrap().len(), before_boxes);

        // 2. Existing draft workflow creates a draft branch without touching main.
        let a2 = ask(
            owner.clone(),
            s.clone(),
            Path(key.clone()),
            Json(json!({"model":"custom","message":"add ft draft"})),
        )
        .await
        .unwrap()
        .0;
        let prop2 = a2["response"]["proposal"].clone();
        let pid2 = txt(&prop2, "id").to_string();
        let draft_res = apply(
            owner.clone(),
            s.clone(),
            Path((p.id.clone(), pid2)),
            Json(json!({
                "mode": "draft",
                "expected_head": prop2["expected_head"],
                "digest": prop2["digest"]
            })),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(draft_res["applied_in_place"], false);
        assert!(draft_res["branch"].as_str().unwrap().starts_with("draft-"));
        assert_eq!(db.read(|c| queries::list_boxes(c, &p.id)).unwrap().len(), before_boxes);

        // 3. Concurrent edit on main causes reviewed-apply to return proposal_stale and preserve the concurrent edit.
        let thread2 = create_thread(owner.clone(), s.clone(), Path(p.id.clone()), Json(json!({})))
            .await
            .unwrap()
            .0;
        let key2 = Path((p.id.clone(), txt(&thread2, "id").to_string()));
        let a3 = ask(
            owner.clone(),
            s.clone(),
            key2,
            Json(json!({"model":"custom","message":"add ft main"})),
        )
        .await
        .unwrap()
        .0;
        let prop3 = a3["response"]["proposal"].clone();
        let pid3 = txt(&prop3, "id").to_string();
        let stations = db
            .read(|c| queries::list_boxes(c, &p.id))
            .unwrap()
            .into_iter()
            .find(|b| b.name == "Stations")
            .unwrap();
        let concurrent_patch = json!({"boxes": { stations.id.clone(): { "name": "Stations Renamed" } }});
        let pid_clone = p.id.clone();
        let expected_head3 = txt(&prop3, "expected_head").to_string();
        let eh_clone = expected_head3.clone();
        db.write(move |c| {
            auto_core::history::edit(c, &pid_clone, "main", &eh_clone, &concurrent_patch, "test", &apps)?;
            Ok(())
        })
        .await
        .unwrap();
        let stale_err = apply(
            owner.clone(),
            s.clone(),
            Path((p.id.clone(), pid3)),
            Json(json!({
                "mode": "apply",
                "expected_head": expected_head3,
                "digest": prop3["digest"]
            })),
        )
        .await
        .unwrap_err();
        assert_eq!(stale_err.code, "proposal_stale");
        let after_boxes = db.read(|c| queries::list_boxes(c, &p.id)).unwrap();
        assert!(after_boxes.iter().any(|b| b.name == "Stations Renamed"));
        assert_eq!(after_boxes.len(), before_boxes);

        // 4. Historical inspection at before_head still shows original "Stations" name.
        let hist_g = db
            .read(|c| auto_core::moment::graph(c, &p.id, Some(&before_head), None))
            .unwrap();
        assert!(hist_g["boxes"].as_array().unwrap().iter().any(|b| b["name"] == "Stations"));

        mock.abort();
        db.shutdown();
    }

    async fn sample_state(tmp: &std::path::Path, kind: &'static str) -> (State<AppState>, String) {
        let cfg = auto_core::CoreConfig {
            data_dir: tmp.to_path_buf(),
            http_allowlist: vec!["127.0.0.1".into()],
            ..Default::default()
        };
        let db = crate::open_db(&cfg).unwrap();
        let fs = crate::open_fs(&cfg).unwrap();
        let store = fs.clone();
        let p = db
            .write(move |c| super::super::samples::create(c, &store, "Sample", kind))
            .await
            .unwrap();
        let vault = crate::open_vault(&cfg).unwrap();
        let apps = auto_apps::build_app_registry();
        let engine = auto_core::engine::Engine::new(cfg.clone(), db.clone(), fs.clone(), vault.clone(), apps.clone());
        let s = State(AppState {
            config: cfg,
            db,
            fs_store: fs,
            vault,
            apps,
            engine,
            ws_hub: crate::ws::WsHub::new(),
            no_auth_local: false,
            headless: true,
            loopback: true,
            started_at: std::time::Instant::now(),
        });
        (s, p.id)
    }

    /// The model looks, gets a proposal wrong, fixes it, and remembers the thread.
    #[tokio::test]
    async fn assistant_looks_things_up_streams_and_corrects_itself() {
        let tmp = tempfile::tempdir().unwrap();
        let (s, pid) = sample_state(tmp.path(), "river-levels").await;
        let db = s.db.clone();
        for name in ["Stations", "Gauge readings"] {
            let id = db.read(|c| queries::list_boxes(c, &pid)).unwrap().into_iter().find(|b| b.name == name).unwrap().id;
            wait_run(&s.engine, &db, &id).await;
            wait_settled(&db, &pid).await;
        }
        let seen = std::sync::Arc::new(parking_lot::Mutex::new(Vec::<Value>::new()));
        let log = seen.clone();
        let routes = Router::new().route("/v1/chat/completions", post(move |Json(v): Json<Value>| {
            let log = log.clone();
            async move {
                let n = { let mut l = log.lock(); l.push(v); l.len() };
                let call = |id: &str, name: &str, args: Value| {
                    let a = args.to_string();
                    let (x, y) = a.split_at(a.len() / 2);
                    vec![
                        json!({"model":"stub-1","choices":[{"delta":{"tool_calls":[{"index":0,"id":id,"function":{"name":name,"arguments":x}}]}}]}),
                        json!({"model":"stub-1","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":y}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":10,"completion_tokens":5}}),
                    ]
                };
                let steps = |rule: &str| json!({"title":"Add feet","summary":"Adds a feet reading.","steps":[
                    {"op":"add","name":"Feet","type":"transform","settings":{"expression":rule,"output_filename":"feet.json"}},
                    {"op":"connect","from":"Convert","to":"Feet","file":"levels.json"}]});
                let chunks = match n {
                    1 => call("a", "read_file", json!({"tool":"Convert","query":"map(.m) | max"})),
                    2 => vec![
                        json!({"model":"stub-1","choices":[{"delta":{"content":"The highest is "}}]}),
                        json!({"model":"stub-1","choices":[{"delta":{"content":"**0.92 m**."},"finish_reason":"stop"}],"usage":{"prompt_tokens":20,"completion_tokens":5}}),
                    ],
                    3 => call("b", "propose_changes", steps("[.[] | {ft: (.name / 0.3048)}]")),
                    _ => call("c", "propose_changes", steps("[.[] | {name, ft: (.m / 0.3048)}]")),
                };
                let text = chunks.iter().map(|c| format!("data: {c}\n\n")).collect::<String>() + "data: [DONE]\n\n";
                ([("content-type", "text/event-stream")], text)
            }
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mock = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        let owner = user("test");
        let policy = json!({"routes":["custom"],"endpoint":format!("http://{addr}/v1"),"custom_model":"stub-1"});
        let _ = provider::configure(owner.clone(), s.clone(), Path(pid.clone()), Json(policy)).await.unwrap();
        let t = create_thread(owner.clone(), s.clone(), Path(pid.clone()), Json(json!({}))).await.unwrap().0;
        let key = (pid.clone(), txt(&t, "id").to_owned());
        let q = "What is the highest level?";
        let gate = ask(owner.clone(), s.clone(), Path(key.clone()), Json(json!({"model":"custom","message":q}))).await.unwrap().0;
        assert!(seen.lock().is_empty(), "nothing is sent before permission");

        let mut headers = HeaderMap::new();
        headers.insert("accept", "text/event-stream".parse().unwrap());
        let r = converse(owner.clone(), s.clone(), Path(key.clone()), headers, Json(json!({"model":"custom","message":q,
            "confirm_egress":true,"egress_digest":gate["egress_digest"],"allow_for_project":true}))).await.unwrap();
        let raw = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        let events: Vec<Value> = String::from_utf8_lossy(&raw).lines().filter_map(|l| l.strip_prefix("data: ")).map(|l| serde_json::from_str(l).unwrap()).collect();
        let kinds: Vec<&str> = events.iter().map(|e| txt(e, "type")).collect();
        assert_eq!(kinds, ["turn", "reset", "step", "delta", "delta", "done"]);
        assert_eq!(events[2]["label"], "Read Convert");
        let done = &events[5]["turn"];
        assert_eq!(done["response"]["text"], "The highest is **0.92 m**.");
        assert_eq!(done["response"]["looked_at"][0]["label"], "Read Convert");
        assert_eq!(done["receipt"]["usage"]["input_tokens"], 30);
        let evidence = seen.lock()[1]["messages"].as_array().unwrap().last().unwrap()["content"].to_string();
        assert!(evidence.contains("0.92"), "{evidence}");

        // Permission covers the follow-up, and the thread is remembered.
        let next = ask(owner.clone(), s.clone(), Path(key.clone()), Json(json!({"model":"custom","message":"Add that in feet"}))).await.unwrap().0;
        assert_eq!(next["status"], "completed", "{next}");
        let sent = seen.lock().clone();
        assert_eq!(sent.len(), 4);
        let said = sent[2]["messages"].to_string();
        assert!(said.contains(q) && said.contains("The highest is **0.92 m**."));
        let fix = sent[3]["messages"].as_array().unwrap().last().unwrap()["content"].to_string();
        assert!(fix.contains("rule failed"), "{fix}");
        let prop = &next["response"]["proposal"];
        assert_eq!(prop["status"], "ready", "{next}");
        assert_eq!(prop["preview"]["verified"], true);
        assert_eq!(prop["preview"]["lines"], json!(["Add Feet", "Connect Convert to Feet"]));
        let applied = apply(owner, s.clone(), Path((pid.clone(), txt(prop, "id").to_owned())),
            Json(json!({"expected_head":prop["expected_head"],"digest":prop["digest"],"mode":"apply"}))).await.unwrap().0;
        assert_eq!(applied["ok"], true);
        assert!(db.read(|c| queries::list_boxes(c, &pid)).unwrap().iter().any(|b| b.name == "Feet"));
        mock.abort();
        db.shutdown();
    }

    #[tokio::test]
    async fn proposed_changes_stay_inside_their_limits() {
        let tmp = tempfile::tempdir().unwrap();
        let (s, pid) = sample_state(tmp.path(), "lease-offers").await;
        let g = s.db.read(|c| auto_core::moment::graph(c, &pid, None, None)).unwrap();
        let desk = lookup::Desk { s: &s, pid: &pid, actor: "test", g: &g, past: false };
        let run = |steps: Value| {
            let a = json!({"title":"T","summary":"S","steps":steps});
            check_intent(&desk, &json!({"message":"x"}), &Value::Null, "propose_changes", &a)
                .and_then(|i| changes::build(&desk, &i).map_err(|e| format!("{e:?}")))
        };
        let name = |app: &str| g["boxes"].as_array().unwrap().iter().find(|b| b["app_id"] == app).map(|b| txt(b, "name").to_owned()).unwrap();
        let (publish, files) = (name("publish_files"), name("asset_table"));
        for bad in [
            json!([{"op":"update","tool":publish,"settings":{"require_review":false}}]),
            json!([{"op":"connect","from":files,"to":publish}]),
            json!([{"op":"add","name":"Get","type":"fetch","settings":{"url":"https://example.org/a?key=1"}}]),
            json!([{"op":"add","name":"Get","type":"fetch","settings":{"url":"https://example.org/a","headers":[]}}]),
            json!([{"op":"add","name":"Leak","type":"transform","settings":{"expression":"env"}}]),
            json!([{"op":"remove","tool":"Not here"}]),
            json!([]),
        ] {
            assert!(run(bad.clone()).is_err(), "{bad}");
        }
        let ok = run(json!([
            {"op":"add","name":"Each morning","type":"timer","settings":{"calendar":{"zone":"America/New_York","time":"08:00:00","weekdays":[1,2,3,4,5]}}},
            {"op":"add","name":"Read page","type":"fetch","settings":{"url":"https://example.org/data"}},
            {"op":"add","name":"Tidy","type":"transform","settings":{"expression":"."}},
            {"op":"connect","from":"Each morning","to":"Read page"},
            {"op":"connect","from":"Read page","to":"Tidy"}])).unwrap();
        let boxes = ok["patch"]["boxes"].as_object().unwrap();
        for b in boxes.values() {
            assert_eq!(b["enabled"], b["app_id"] == "transform_data", "{b}");
        }
        let x = |n: &str| boxes.values().find(|b| b["name"] == n).unwrap()["pos_x"].as_f64().unwrap();
        assert!(x("Each morning") < x("Read page") && x("Read page") < x("Tidy"));
        assert!(ok["patch"]["edges"].as_object().unwrap().values().any(|e| e["kind"] == "trigger"));
        s.db.shutdown();
    }
}
