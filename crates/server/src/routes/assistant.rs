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
    http::StatusCode,
    routing::{get, post, put},
    Json, Router,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[path = "assistant/compose.rs"]
mod compose;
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
        .route("/projects/:project/threads/:id/messages", post(ask))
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

async fn apply(
    u: AuthUser,
    State(s): State<AppState>,
    Path((p, id)): Key,
    Json(req): Json<Value>,
) -> Out {
    u.require_scope("projects:write")?;
    let pid = project(&s, &u, &p)?;
    let apps = s.apps.clone();
    let result =
        s.db.write(move |c| {
            let v = proposal(c, &pid, &u.user_id, &id)?;
            require_ready(&v)?;
            let branch = txt(&v, "branch");
            let base = txt(&v, "expected_head");
            if req["expected_head"] != base
                || req["digest"] != v["digest"]
                || history::graph(c, &pid, Some(branch))?["head"] != base
            {
                return Err(stale());
            }
            compose::check_source(c, &pid, &v["source"])?;
            let target = txt(&v, "target_branch");
            if branch == "main" {
                history::branch(c, &pid, target, Some(branch), &u.user_id)?;
            }
            let mut outcome = history::edit(c, &pid, target, base, &v["patch"], &u.user_id, &apps)?;
            c.execute(
                "UPDATE assistant_proposals SET status='applied' WHERE id=? AND status='ready'",
                [&id],
            )?;
            c.execute(
                "UPDATE assistant_threads SET branch=? WHERE id=? AND pid=? AND branch=?",
                params![target, v["thread"].as_str(), pid, branch],
            )?;
            outcome["ok"] = json!(true);
            outcome["branch"] = json!(target);
            Ok(outcome)
        })
        .await;
    match result {
        Err(CoreError::Conflict(_)) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "proposal_stale",
            "The base or evidence changed. Keep the draft and refresh the comparison.",
        )),
        v => Ok(Json(v?)),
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

async fn ask(
    u: AuthUser,
    State(s): State<AppState>,
    Path((p, tid)): Key,
    Json(req): Json<Value>,
) -> Out {
    let pid = project(&s, &u, &p)?;
    let actor = u.user_id;
    if txt(&req, "message").trim().is_empty() || req.to_string().len() > 24576 {
        return Err(ApiError::bad_request("Use a short question up to 24 KiB"));
    }
    let id = new_ulid();
    let (thread_doc,g,prev)=s.db.read(|c|{
 let doc=thread(c,&pid,&actor,&tid)?;
 let at=req["at"].as_str().filter(|s|*s!="live").unwrap_or(txt(&doc,"branch"));
 let g=auto_core::moment::graph(c,&pid,Some(at),req["time"].as_str())?;
 let prior=rows(c,"SELECT json_set(payload,'$.context',json_extract(response,'$.context'),'$.answer',json_extract(response,'$.text')) FROM assistant_turns WHERE thread=? ORDER BY rowid DESC LIMIT 1",[&tid])?.pop().unwrap_or_default();
 Ok((doc,g,prior))
 })?;
    let route = provider::Request::new(&s, &pid, &actor, &req, &prev, &g)?;
    let model = txt(&route.profile, "key").to_owned();
    let manual = req["kind"] == "human";
    if route.remote && !manual {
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
        if req["confirm_egress"] != true || req["egress_digest"] != token {
            return Ok(Json(
                json!({"status":"confirmation_required","route":route.profile,"scope":route.scope,"egress_digest":token,"response":{"kind":"open_action","text":"Review the destination and message, then confirm sending these fields for this turn."}}),
            ));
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
        let generate = route.generate(&s, &pid);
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
    let past = req["at"]
        .as_str()
        .is_some_and(|v| v != "live" && v != thread_doc["branch"]);
    let computed = if matches!(
        txt(&intent, "kind"),
        "human" | "answer" | "clarify" | "unsupported"
    ) {
        Ok(intent.clone())
    } else {
        compose::answer(&s, &pid, &actor, &g, &req, &prev, &intent, past)
    };
    let mut status = if matches!(outcome, "failed" | "outcome_uncertain") {
        "failed"
    } else {
        "completed"
    };
    let mut response=computed.unwrap_or_else(|e|{
 status="failed";json!({"kind":"unsupported","text":match e{ CoreError::Validation(msg)=>msg,_=>"Recorded evidence unavailable.".into() }})
 });
    if txt(&intent, "kind") == "brief"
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
 let mut prop=json!({"id":key,"actor":actor,"thread":tid,"turn":id,"title":response["title"],"expected_head":g["head"],"branch":branch,"target_branch":target,"at":g["cursor"],"source":response["source"],"patch":patch,"expires_at":expires,"required_scope":"projects:write"});
 prop["digest"]=json!(sha256_hex(prop.to_string().as_bytes()));
 c.execute("INSERT INTO assistant_proposals VALUES(?,?,?,'ready',?)",params![key,id,prop.to_string(),expires])?;
 }
 c.execute("UPDATE assistant_turns SET response=?,status=? WHERE id=?",params![response.to_string(),status,id])?;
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
        assert_eq!(v["stream"],false);
        assert!(v["messages"][1]["content"].as_str().unwrap().contains("help"));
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
}
