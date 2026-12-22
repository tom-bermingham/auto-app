use reqwest::{
    multipart::{Form, Part},
    Client, Method, RequestBuilder, Response,
};
use serde_json::{json, Value};
use std::{
    process::{Child, Command},
    time::Duration,
};

struct Host {
    child: Child,
    _dir: tempfile::TempDir,
    url: String,
    client: Client,
    cookie: String,
    csrf: String,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn body(r: Response) -> Value {
    let status = r.status();
    let bytes = r.text().await.unwrap();
    assert!(status.is_success(), "{status}: {bytes}");
    serde_json::from_str(&bytes).unwrap()
}
impl Host {
    async fn new() -> Self {
        Self::configured("").await
    }
    async fn configured(config: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.toml"), config).unwrap();
        // Let the child own the socket from bind onward. Reserving and
        // releasing a port here races with other parallel test processes.
        let log = dir.path().join("server.log");
        let child = Command::new(env!("CARGO_BIN_EXE_auto"))
            .env_clear()
            .stderr(std::fs::File::create(&log).unwrap())
            .env("AUTO_ADMIN_PASSWORD", "test-only-password")
            .arg("--data-dir")
            .arg(dir.path())
            .args(["serve", "--listen", "127.0.0.1:0", "--seed-starter=false"])
            .spawn()
            .unwrap();
        let mut host = Self {
            child,
            _dir: dir,
            url: String::new(),
            client: Client::builder()
                .timeout(Duration::from_secs(12))
                .build()
                .unwrap(),
            cookie: String::new(),
            csrf: String::new(),
        };
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                assert!(host.child.try_wait().unwrap().is_none());
                let output = std::fs::read_to_string(&log).unwrap();
                if let Some((_, address)) = output.split_once("AUTO engine listening on ") {
                    if let Some((url, _)) = address.split_once(' ') {
                        host.url = url.to_owned();
                    }
                }
                if !host.url.is_empty()
                    && host
                        .client
                        .get(format!("{}/api/health/live", host.url))
                        .send()
                        .await
                        .is_ok()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .unwrap();
        let res = host
            .client
            .post(format!("{}/api/auth/login", host.url))
            .json(&json!({"username":"admin","password":"test-only-password"}))
            .send()
            .await
            .unwrap();
        host.cookie = res.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .into();
        host.csrf = body(res).await["csrf_token"].as_str().unwrap().into();
        host
    }
    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.client
            .request(method, format!("{}/api/{path}", self.url))
            .header("cookie", &self.cookie)
            .header("x-csrf-token", &self.csrf)
    }
    async fn get(&self, path: &str) -> Value {
        body(self.request(Method::GET, path).send().await.unwrap()).await
    }
    async fn post(&self, path: &str, v: Value) -> Value {
        body(
            self.request(Method::POST, path)
                .json(&v)
                .send()
                .await
                .unwrap(),
        )
        .await
    }
    async fn allow(&self, pid: &str, id: &str) {
        let b = self.get(&format!("boxes/{id}")).await["box"].clone();
        assert_eq!(b["enabled"], false);
        let choice = self
            .post(
                &format!("v2/projects/{pid}/activations"),
                json!({"box_id":id,"revision":b["config_rev"],"enabled":true}),
            )
            .await;
        assert_eq!(choice["box"]["enabled"], true);
    }
    async fn generation(&self, id: &str) -> String {
        let mut latest = Value::Null;
        for _ in 0..150 {
            latest = self.get(&format!("boxes/{id}")).await;
            if let Some(g) = latest["box"]["current_generation_id"].as_str() {
                return g.into();
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("No generation: {latest}")
    }
}

async fn wait_for_count(db: &rusqlite::Connection, sql: &str, expected: i64) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let actual: i64 = db.query_row(sql, [], |row| row.get(0)).unwrap();
        if actual == expected {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{sql}: expected {expected}, got {actual}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn timer_replay_is_unique_and_manual_run_preserves_cursor() {
    let h = Host::new().await;
    let project = h.post("projects", json!({"name":"Schedule"})).await;
    let pid = project["project"]["id"].as_str().unwrap();
    let now = auto_core::now_ms();
    let first = now - 3_601_000;
    let timer=h.post(&format!("projects/{pid}/boxes"),json!({"app_id":"timer","config":{
        "interval_seconds":3600,"anchor_utc_ms":first,"misfire_policy":"bounded_replay","max_replay":2
    }})).await;
    let id = timer["box"]["id"].as_str().unwrap();
    h.allow(pid, id).await;
    let db = rusqlite::Connection::open(h._dir.path().join("auto.sqlite3")).unwrap();
    let cursor = || {
        db.query_row("SELECT next_due_ms FROM timer_schedules", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };
    let next = cursor();
    assert_eq!(next, first + 7_200_000);
    h.post(&format!("boxes/{id}/runs"), json!({})).await;
    h.generation(id).await;
    assert_eq!(cursor(), next);
    wait_for_count(&db, "SELECT count(*) FROM timer_ticks", 0).await;
    let target = h
        .post(
            &format!("projects/{pid}/boxes"),
            json!({"app_id":"asset_table"}),
        )
        .await;
    h.post(
        &format!("projects/{pid}/edges"),
        json!({
            "source_box_id":id,"source_port":"tick","kind":"trigger",
            "dest_box_id":target["box"]["id"],"dest_port":"trigger"
        }),
    )
    .await;
    for _ in 0..2 {
        db.execute("UPDATE timer_schedules SET next_due_ms=?1", [first])
            .unwrap();
        wait_for_count(
            &db,
            &format!("SELECT count(*) FROM timer_schedules WHERE next_due_ms={next}"),
            1,
        )
        .await;
        wait_for_count(&db,"SELECT count(*) FROM timer_ticks tt JOIN triggers t ON t.box_id=tt.box_id AND json_extract(t.payload_json,'$.scheduled_at_ms')=tt.scheduled_at_ms JOIN executions e ON e.trigger_id=t.id JOIN generations g ON g.execution_id=e.id WHERE e.state='succeeded' AND g.file_count=0",2).await;
        assert_eq!(cursor(), next);
        wait_for_count(&db, "SELECT count(*) FROM triggers WHERE cause='timer'", 2).await;
        wait_for_count(&db,"SELECT count(*) FROM triggers t JOIN timer_ticks tt
            ON json_extract(t.payload_json,'$.scheduled_at_ms')=tt.scheduled_at_ms
            JOIN executions e ON e.trigger_id=t.id WHERE t.cause='upstream' AND e.state='succeeded'",2).await;
        wait_for_count(
            &db,
            "SELECT count(*) FROM outbox WHERE state='delivered'",
            2,
        )
        .await;
        wait_for_count(&db, "SELECT count(*) FROM execution_inputs", 0).await;
    }
}

async fn join_graph(h: &Host, policies: &[&str]) -> (String, String) {
    let project = h.post("projects", json!({"name":"Fan in"})).await;
    let pid = project["project"]["id"].as_str().unwrap();
    let path = format!("projects/{pid}/boxes");
    let mut sources = vec![];
    for name in ["left", "right"] {
        let b = h
            .post(
                &path,
                json!({"name":name,"app_id":"input_form","config":{"fields":[]}}),
            )
            .await;
        sources.push(b["box"]["id"].as_str().unwrap().to_owned());
    }
    for policy in policies {
        let b=h.post(&path,json!({"name":policy,"app_id":"transform_data","fan_in_policy":policy,"config":{"mode":"collection","expression":r#"[.left["input.json"].values.n, .right["input.json"].values.n]"#}})).await;
        for (src, alias) in sources.iter().zip(["left", "right"]) {
            h.post(
                &format!("projects/{pid}/edges"),
                json!({"source_box_id":src,"dest_box_id":b["box"]["id"],"alias":alias}),
            )
            .await;
        }
    }
    (
        format!("boxes/{}/runs", sources[0]),
        format!("boxes/{}/runs", sources[1]),
    )
}

#[tokio::test]
async fn fan_in_pins_mixed_ages_coalesces_and_deduplicates_replay() {
    let h = Host::new().await;
    let (left, right) = join_graph(&h, &["fifo", "coalesce"]).await;
    let db = rusqlite::Connection::open(h._dir.path().join("auto.sqlite3")).unwrap();
    for n in 1..=2 {
        h.post(&left, json!({"form_payload":{"values":{"n":n}}}))
            .await;
        wait_for_count(
            &db,
            "SELECT count(*) FROM outbox WHERE state='delivered'",
            2 * n,
        )
        .await;
        wait_for_count(
            &db,
            "SELECT count(*) FROM executions WHERE state='waiting_inputs'",
            n + 1,
        )
        .await;
        wait_for_count(
            &db,
            "SELECT count(*) FROM file_pins WHERE holder_kind='execution'",
            n + 1,
        )
        .await;
    }
    h.post(&right, json!({"form_payload":{"values":{"n":3}}}))
        .await;
    wait_for_count(
        &db,
        "SELECT count(*) FROM executions WHERE state='succeeded'",
        7,
    )
    .await;
    wait_for_count(&db,"SELECT count(*) FROM events WHERE event_type='trigger.coalesced' AND json_extract(detail_json,'$.trigger_id') IS NOT NULL",2).await;
    wait_for_count(
        &db,
        "SELECT count(*) FROM file_pins WHERE holder_kind='execution'",
        0,
    )
    .await;
    let outputs = |policy: &str| {
        let mut stmt=db.prepare("SELECT f.rel_path FROM files f JOIN generations g ON f.generation_id=g.id JOIN boxes b ON g.box_id=b.id WHERE b.name=?1 ORDER BY g.gen_seq").unwrap();
        stmt.query_map([policy], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|path| {
                serde_json::from_slice::<Value>(
                    &std::fs::read(h._dir.path().join(path.unwrap())).unwrap(),
                )
                .unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        outputs("fifo"),
        vec![json!([1, 3]), json!([2, 3]), json!([2, 3])]
    );
    assert_eq!(outputs("coalesce"), vec![json!([2, 3])]);
    // Simulate recovery replaying already accepted notifications.
    assert_eq!(
        db.execute(
            "UPDATE outbox SET state='pending' WHERE state='delivered'",
            []
        )
        .unwrap(),
        6
    );
    wait_for_count(
        &db,
        "SELECT count(*) FROM outbox WHERE state='delivered'",
        6,
    )
    .await;
    assert_eq!(
        db.query_row("SELECT count(*) FROM executions", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        9
    );
}

#[tokio::test]
async fn queued_cancellation_and_upstream_failure_preserve_last_publication() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = socket.local_addr().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let service = axum::Router::new().route(
        "/",
        axum::routing::get({
            let calls = calls.clone();
            let started = started.clone();
            let release = release.clone();
            move || {
                let n = calls.fetch_add(1, Ordering::SeqCst);
                let started = started.clone();
                let release = release.clone();
                async move {
                    use axum::response::IntoResponse;
                    match n {
                        0 => {
                            started.notify_one();
                            release.notified().await;
                            (
                                [("link", "</?page=2>; rel=\"next\"")],
                                axum::Json(json!({"n":1})),
                            )
                                .into_response()
                        }
                        1 => axum::Json(json!({"n":2})).into_response(),
                        2..=4 => (
                            axum::http::StatusCode::SERVICE_UNAVAILABLE,
                            [("retry-after", "0")],
                        )
                            .into_response(),
                        5 => (
                            axum::http::StatusCode::SERVICE_UNAVAILABLE,
                            [("retry-after", "60")],
                        )
                            .into_response(),
                        _ => {
                            started.notify_one();
                            release.notified().await;
                            axum::Json(json!({"n":99})).into_response()
                        }
                    }
                }
            }
        }),
    );
    let provider = tokio::spawn(async move { axum::serve(socket, service).await.unwrap() });
    let h = Host::configured(&format!("http_allowlist = [\"{addr}\"]")).await;
    let db = rusqlite::Connection::open(h._dir.path().join("auto.sqlite3")).unwrap();
    let project = h.post("projects", json!({"name":"Last good feed"})).await;
    let pid = project["project"]["id"].as_str().unwrap();
    let path = format!("projects/{pid}/boxes");
    let fetch=h.post(&path,json!({"app_id":"fetch_data","config":{"url":format!("http://{addr}/"),"pagination":{"mode":"next_link_header","max_pages":2}}})).await;
    let transform=h.post(&path,json!({"app_id":"transform_data","config":{"mode":"collection","expression":"[.pages[] | .n] | add","output_filename":"data.json"}})).await;
    let publish=h.post(&path,json!({"app_id":"publish_files","config":{"mode":"stable","slots":[{"slot_name":"data.json","source_filter":"data.json"}]}})).await;
    let src = fetch["box"]["id"].as_str().unwrap();
    h.allow(pid, src).await;
    h.allow(pid, publish["box"]["id"].as_str().unwrap()).await;
    let mid = transform["box"]["id"].as_str().unwrap();
    let dst = publish["box"]["id"].as_str().unwrap();
    for (a, b) in [(src, mid), (mid, dst)] {
        h.post(
            &format!("projects/{pid}/edges"),
            json!({"source_box_id":a,"dest_box_id":b,"alias":"pages"}),
        )
        .await;
    }
    let run = format!("boxes/{src}/runs");
    h.post(&run, json!({})).await;
    tokio::time::timeout(Duration::from_secs(4), started.notified())
        .await
        .unwrap();
    let queued = h.post(&run, json!({})).await;
    let cancel = |r: &Value| format!("executions/{}/cancel", r["execution_id"].as_str().unwrap());
    h.post(&cancel(&queued), json!({})).await;
    release.notify_one();
    let good = h.generation(dst).await;
    let caps = h.get(&format!("boxes/{dst}/capabilities")).await;
    let url = format!(
        "{}/data.json",
        caps["capabilities"][0]["url"].as_str().unwrap()
    );
    assert_eq!(
        body(h.client.get(&url).send().await.unwrap()).await,
        json!(3)
    );
    h.post(&run, json!({})).await;
    wait_for_count(
        &db,
        "SELECT count(*) FROM executions WHERE state='failed' AND error_code='http_503'",
        1,
    )
    .await;
    assert_eq!(calls.load(Ordering::SeqCst), 5);
    assert!(h.get(&format!("boxes/{src}")).await["box"]["current_generation_id"].is_null());
    let retrying = h.post(&run, json!({})).await;
    wait_for_count(
        &db,
        "SELECT count(*) FROM attempts a JOIN executions e ON e.id=a.execution_id
        WHERE e.state='queued' AND a.error_code='http_503'",
        1,
    )
    .await;
    h.post(&cancel(&retrying), json!({})).await;
    // The next job must start without waiting for the 60-second retry timer.
    let active = h.post(&run, json!({})).await;
    tokio::time::timeout(Duration::from_secs(4), started.notified())
        .await
        .unwrap();
    h.post(&cancel(&active), json!({})).await;
    release.notify_one();
    wait_for_count(
        &db,
        "SELECT count(*) FROM executions WHERE state='cancelled'",
        3,
    )
    .await;
    wait_for_count(
        &db,
        "SELECT count(*) FROM attempts WHERE state='cancelled'",
        1,
    )
    .await;
    wait_for_count(&db, "SELECT count(*) FROM outbox", 2).await;
    wait_for_count(&db, "SELECT count(*) FROM generations", 3).await;
    assert_eq!(good, h.generation(dst).await);
    assert_eq!(
        body(h.client.get(&url).send().await.unwrap()).await,
        json!(3)
    );
    provider.abort();
}

#[tokio::test]
async fn waiting_inputs_expire_without_new_upstream_events() {
    let h = Host::configured("wait_deadline_ms = 100").await;
    let (left, _) = join_graph(&h, &["fifo"]).await;
    let db = rusqlite::Connection::open(h._dir.path().join("auto.sqlite3")).unwrap();
    h.post(&left, json!({"form_payload":{"values":{"n":1}}}))
        .await;
    wait_for_count(&db,"SELECT count(*) FROM executions WHERE state='expired' AND error_code='wait_deadline_expired'",1).await;
    wait_for_count(
        &db,
        "SELECT count(*) FROM file_pins WHERE holder_kind='execution'",
        0,
    )
    .await;
    wait_for_count(
        &db,
        "SELECT count(*) FROM events WHERE event_type='execution.expired'",
        1,
    )
    .await;
}

#[tokio::test]
async fn public_review_exposes_only_waiting_inputs_and_resumes_once() {
    let h = Host::new().await;
    let project = h.post("projects", json!({"name":"Reviews"})).await;
    let pid = project["project"]["id"].as_str().unwrap();
    let path = format!("projects/{pid}/boxes");
    let a = h.post(&path, json!({"app_id":"input_form"})).await;
    let b = h
        .post(
            &path,
            json!({"app_id":"input_form","config":{"hitl_review_files":true,"fields":[]}}),
        )
        .await;
    let source = a["box"]["id"].as_str().unwrap();
    let review = b["box"]["id"].as_str().unwrap();
    h.post(
        &format!("projects/{pid}/edges"),
        json!({"source_box_id":source,"dest_box_id":review}),
    )
    .await;
    let cap = h
        .post(
            &format!("boxes/{review}/capabilities"),
            json!({"kind":"public_form"}),
        )
        .await;
    let url = cap["url"].as_str().unwrap();
    let schema = url.replace("/f/", "/api/public/forms/");
    let submit = || {
        h.client
            .post(format!("{url}/submit"))
            .multipart(Form::new().text("approval", "yes"))
    };
    assert_eq!(submit().send().await.unwrap().status(), 409);
    h.post(
        &format!("boxes/{source}/runs"),
        json!({"form_payload":{"query":"review me"}}),
    )
    .await;
    let waiting = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let ctx = body(h.client.get(&schema).send().await.unwrap()).await;
            if ctx["waiting_execution_id"].is_string() {
                break ctx;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap();
    let file = format!(
        "{}{}",
        h.url,
        waiting["review_files"][0]["url"].as_str().unwrap()
    );
    assert_eq!(
        body(h.client.get(&file).send().await.unwrap()).await["query"],
        "review me"
    );
    let db = rusqlite::Connection::open(h._dir.path().join("auto.sqlite3")).unwrap();
    h.post(
        &format!("boxes/{source}/runs"),
        json!({"form_payload":{"query":"second"}}),
    )
    .await;
    wait_for_count(
        &db,
        "SELECT count(*) FROM executions WHERE state='waiting_human'",
        2,
    )
    .await;
    let decide = |id: &str, reject: bool| {
        h.client
            .post(format!("{url}/submit?execution_id={id}&reject={reject}"))
            .multipart(Form::new().text("approval", "yes"))
    };
    let first = waiting["waiting_execution_id"].as_str().unwrap();
    assert_eq!(submit().send().await.unwrap().status(), 409);
    let accepted = body(decide(first, false).send().await.unwrap()).await;
    assert_eq!(accepted["execution_id"], waiting["waiting_execution_id"]);
    h.generation(review).await;
    assert_eq!(h.client.get(&file).send().await.unwrap().status(), 404);
    for reject in [true, false] {
        assert_eq!(decide(first, reject).send().await.unwrap().status(), 409);
    }
    let second = body(h.client.get(&schema).send().await.unwrap()).await;
    let next = second["waiting_execution_id"].as_str().unwrap();
    assert_ne!(next, first);
    let rejected = body(decide(next, true).send().await.unwrap()).await;
    assert_eq!(rejected["status"], "rejected");
    wait_for_count(
        &db,
        "SELECT count(*) FROM executions WHERE state='cancelled'",
        1,
    )
    .await;
    wait_for_count(
        &db,
        "SELECT count(*) FROM file_pins WHERE holder_kind='execution'",
        0,
    )
    .await;
    wait_for_count(&db, "SELECT count(*) FROM generations", 3).await;
    wait_for_count(&db, "SELECT count(*) FROM outbox", 2).await;
    assert_eq!(submit().send().await.unwrap().status(), 409);
}

#[tokio::test]
async fn cookies_csrf_token_scope_and_revocation() {
    let h = Host::new().await;
    let url = format!("{}/api/projects", h.url);
    let project = json!({"name":"First"});
    assert_eq!(h.client.get(&url).send().await.unwrap().status(), 401);
    assert_eq!(
        h.client
            .post(&url)
            .header("cookie", &h.cookie)
            .json(&project)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        h.request(Method::POST, "projects")
            .header("origin", "https://invalid.example")
            .json(&project)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let token = h
        .post(
            "tokens",
            json!({"name":"reader","scopes":["projects:read"]}),
        )
        .await;
    let raw = token["token"].as_str().unwrap();
    assert_eq!(h.get("tokens").await["tokens"][0]["name"], "reader");
    assert_eq!(
        h.client
            .get(&url)
            .bearer_auth(raw)
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        h.client
            .get(&url)
            .header("cookie", format!("auto_session={raw}"))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        h.client
            .post(&url)
            .bearer_auth(raw)
            .json(&project)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    body(
        h.request(
            Method::DELETE,
            &format!("tokens/{}", token["id"].as_str().unwrap()),
        )
        .send()
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(
        h.client
            .get(&url)
            .bearer_auth(raw)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    h.post("auth/logout", json!({})).await;
    assert_eq!(
        h.request(Method::GET, "projects")
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
}

#[tokio::test]
async fn archived_project_is_hidden_until_restored() {
    let h = Host::new().await;
    let project = h.post("projects", json!({"name":"Kept"})).await;
    let path = format!("projects/{}", project["project"]["id"].as_str().unwrap());
    let status = |method: Method, path: String| {
        let r = h.request(method, &path).json(&json!({}));
        async move { r.send().await.unwrap().status() }
    };
    // Only an archived project can be restored, and nothing else can reach it.
    let restore = format!("{path}/restore");
    assert_eq!(status(Method::POST, restore.clone()).await, 404);
    assert_eq!(status(Method::DELETE, path.clone()).await, 200);
    assert_eq!(status(Method::GET, format!("{path}/graph")).await, 404);
    assert_eq!(status(Method::POST, restore).await, 200);
    assert_eq!(status(Method::GET, format!("{path}/graph")).await, 200);
}

#[tokio::test]
async fn public_form_upload_range_and_idempotent_run() {
    let h = Host::new().await;
    let project = h.post("projects", json!({"name":"Forms"})).await;
    let pid = project["project"]["id"].as_str().unwrap();
    let b = h
        .post(
            &format!("projects/{pid}/boxes"),
            json!({
                "app_id":"input_form","config":{"fields":[
                    {"name":"title","type":"text","required":true},
                    {"name":"file","type":"file","max_bytes":7}
                ]}
            }),
        )
        .await;
    let id = b["box"]["id"].as_str().unwrap();
    let cap = h
        .post(
            &format!("boxes/{id}/capabilities"),
            json!({"kind":"public_form","max_uses":1}),
        )
        .await;
    let url = format!("{}/submit", cap["url"].as_str().unwrap());
    let invalid = Form::new().part("file", Part::bytes(vec![42]).file_name("unused.bin"));
    assert_eq!(
        h.client
            .post(&url)
            .multipart(invalid)
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    let draft_dir = h._dir.path().join("drafts").join(id);
    assert_eq!(std::fs::read_dir(&draft_dir).unwrap().count(), 0);
    for (name, status) in [("file", 413), ("undeclared", 400)] {
        let form = Form::new()
            .text("title", "Testing")
            .part(name, Part::bytes(vec![42; 8]).file_name("too-big.bin"));
        assert_eq!(
            h.client
                .post(&url)
                .multipart(form)
                .send()
                .await
                .unwrap()
                .status(),
            status
        );
        assert_eq!(std::fs::read_dir(&draft_dir).unwrap().count(), 0);
    }
    let submit = || {
        h.client.post(&url).multipart(
            Form::new().text("title", "Testing").part(
                "file",
                Part::bytes(b"abcdefg".to_vec())
                    .file_name("../../example.html")
                    .mime_str("text/html")
                    .unwrap(),
            ),
        )
    };
    let (a, b) = tokio::join!(submit().send(), submit().send());
    let mut statuses = [a.unwrap().status().as_u16(), b.unwrap().status().as_u16()];
    statuses.sort();
    assert_eq!(statuses, [200, 404]);
    let gen = h.generation(id).await;
    // v2.3 retains exactly the accepted submission's bytes for offline retries.
    // Both losing and rejected requests must leave no unowned staging files.
    let db = rusqlite::Connection::open(h._dir.path().join("auto.sqlite3")).unwrap();
    assert_eq!(std::fs::read_dir(&draft_dir).unwrap().count(), 1);
    let (rel, hash): (String, String) = db
        .query_row("SELECT rel_path,sha256 FROM asset_evidence", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    let captured = std::fs::read(h._dir.path().join(rel)).unwrap();
    assert_eq!(captured, b"abcdefg");
    assert_eq!(hash, auto_core::vault::sha256_hex(&captured));
    let files = h.get(&format!("generations/{gen}/files")).await;
    let html = files["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["display_name"] == "example.html")
        .unwrap();
    let path = format!("files/{}/content", html["id"].as_str().unwrap());
    let res = h
        .request(Method::GET, &path)
        .header("range", "bytes=-3")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 206);
    assert!(res.headers()["content-disposition"]
        .to_str()
        .unwrap()
        .starts_with("attachment"));
    let etag = res.headers()["etag"].clone();
    assert_eq!(res.text().await.unwrap(), "efg");
    assert_eq!(
        h.request(Method::GET, &path)
            .header("if-none-match", etag)
            .send()
            .await
            .unwrap()
            .status(),
        304
    );
    assert_eq!(
        h.request(Method::GET, &path)
            .header("range", "bytes=8-")
            .send()
            .await
            .unwrap()
            .status(),
        416
    );
    let run = || {
        h.request(Method::POST, &format!("boxes/{id}/runs"))
            .header("idempotency-key", "one")
            .json(&json!({"form_payload":{"title":"again"}}))
    };
    let first = run().send().await.unwrap();
    assert_eq!(first.status(), 202);
    let eid = body(first).await["execution_id"].clone();
    assert!(eid.is_string());
    assert_eq!(body(run().send().await.unwrap()).await["execution_id"], eid);
}

#[tokio::test]
async fn graph_batch_is_atomic_and_conflict_checked() {
    let h = Host::new().await;
    let project = h.post("projects", json!({"name":"Batch"})).await;
    let id = project["project"]["id"].as_str().unwrap();
    let path = format!("projects/{id}/graph");
    let rev = &project["project"]["graph_rev"];
    let op = json!({"op":"create_box","app_id":"input_form"});
    let patch = |ops: Vec<Value>| {
        h.request(Method::PATCH, &path)
            .json(&json!({"expected_graph_rev":rev,"operations":ops}))
    };
    let fail = patch(vec![
        op.clone(),
        json!({"op":"delete_box","box_id":"missing"}),
    ])
    .send()
    .await
    .unwrap();
    assert_eq!(fail.status(), 404);
    assert_eq!(h.get(&path).await["boxes"], json!([]));
    let saved = body(patch(vec![op.clone(), op.clone()]).send().await.unwrap()).await;
    assert_eq!(saved["boxes"].as_array().unwrap().len(), 2);
    assert_eq!(patch(vec![op]).send().await.unwrap().status(), 409);
    let events = h.get(&format!("projects/{id}/events")).await;
    assert!(events["events"][0]["actor_user_id"].is_string());
}

#[tokio::test]
async fn online_backup_requires_complete_inventory_and_restores_paused() {
    let h = Host::new().await;
    let project = h
        .post("templates/asset-offer-feed/instantiate", json!({}))
        .await;
    let graph = h
        .get(&format!(
            "projects/{}/graph",
            project["project"]["id"].as_str().unwrap()
        ))
        .await;
    let assets = graph["boxes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["app_id"] == "asset_table")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let form = Form::new().part("asset", Part::bytes(vec![1, 2, 3]).file_name("asset.bin"));
    body(
        h.request(Method::POST, &format!("boxes/{assets}/assets?commit=true"))
            .multipart(form)
            .send()
            .await
            .unwrap(),
    )
    .await;
    h.generation(assets).await;
    let scratch = tempfile::tempdir().unwrap();
    let backup = scratch.path().join("backup");
    let restored = scratch.path().join("restored");
    let output = Command::new(env!("CARGO_BIN_EXE_auto"))
        .env_clear()
        .arg("--data-dir")
        .arg(h._dir.path())
        .arg("backup")
        .arg(&backup)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    let restore = || {
        Command::new(env!("CARGO_BIN_EXE_auto"))
            .env_clear()
            .arg("restore")
            .arg(&backup)
            .arg(&restored)
            .output()
            .unwrap()
    };
    let path = backup.join("backup_manifest.json");
    let bytes = std::fs::read(&path).unwrap();
    let mut manifest: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(!manifest["generations"].as_array().unwrap().is_empty());
    for generation in manifest["generations"].as_array_mut().unwrap() {
        let files = generation["files"].as_array_mut().unwrap();
        let count = files.len();
        files.retain(|f| !f[0].as_str().unwrap().ends_with("/manifest.json"));
        assert_eq!(files.len() + 1, count);
    }
    std::fs::write(&path, manifest.to_string()).unwrap();
    assert!(!restore().status.success());
    assert!(!restored.exists());
    std::fs::write(&path, bytes).unwrap();
    let result = restore();
    assert!(result.status.success(), "{:?}", result);
    let paused = || {
        let db = rusqlite::Connection::open(restored.join("auto.sqlite3")).unwrap();
        auto_core::db::queries::is_restored_paused(&db).unwrap()
    };
    assert!(paused());
    assert!(Command::new(env!("CARGO_BIN_EXE_auto"))
        .env_clear()
        .arg("--data-dir")
        .arg(&restored)
        .arg("resume")
        .status()
        .unwrap()
        .success());
    assert!(!paused());
}

#[tokio::test]
async fn asset_bundle_round_trip_is_atomic_and_checks_contents() {
    let h = Host::new().await;
    let project = h.post("projects", json!({"name":"Portable library"})).await;
    let pid = project["project"]["id"].as_str().unwrap();
    let source = h
        .post(
            &format!("projects/{pid}/boxes"),
            json!({"app_id":"asset_table","name":"My Library"}),
        )
        .await;
    let id = source["box"]["id"].as_str().unwrap();
    let path = format!("boxes/{id}/assets");
    let db = rusqlite::Connection::open(h._dir.path().join("auto.sqlite3")).unwrap();
    let payload = b"\0opaque-bundle-bytes\xff".repeat(7000);
    let upload = Form::new().part(
        "file",
        Part::bytes(payload.clone())
            .file_name("résumé #1.dat")
            .mime_str("application/x-auto-test")
            .unwrap(),
    );
    body(
        h.request(Method::POST, &path)
            .multipart(upload)
            .send()
            .await
            .unwrap(),
    )
    .await;
    wait_for_count(&db, "SELECT count(*) FROM asset_drafts", 1).await;
    wait_for_count(&db, "SELECT count(*) FROM executions", 0).await;
    h.post(&format!("{path}/commit"), json!({})).await;
    h.generation(id).await;
    let bundle = h
        .request(Method::GET, &format!("projects/{pid}/export?bundle=true"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let import = |data: Vec<u8>| {
        h.request(Method::POST, "projects/import")
            .header("content-type", "application/zstd")
            .body(data)
    };
    let mut tar = zstd::decode_all(bundle.as_ref()).unwrap();
    let offset = tar.windows(20).position(|w| w == &payload[..20]).unwrap();
    tar[offset] ^= 1;
    let rejected = import(zstd::encode_all(tar.as_slice(), 1).unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(rejected.status(), 400);
    assert!(rejected.text().await.unwrap().contains("checksum"));
    wait_for_count(&db, "SELECT count(*) FROM projects", 1).await;
    wait_for_count(&db, "SELECT count(*) FROM asset_drafts", 0).await;
    let imported = body(import(bundle.to_vec()).send().await.unwrap()).await;
    let new_pid = imported["project"]["id"].as_str().unwrap();
    assert_ne!(pid, new_pid);
    let state = h.get(&format!("v2/projects/{new_pid}/state")).await;
    assert_eq!(state["paused"], false);
    h.post(
        &format!("v2/projects/{new_pid}/state"),
        json!({"paused":false,"version":state["version"]}),
    )
    .await;
    let graph = h.get(&format!("projects/{new_pid}/graph")).await;
    let new_id = graph["boxes"][0]["id"].as_str().unwrap();
    let assets = h.get(&format!("boxes/{new_id}/assets")).await;
    assert_eq!(assets["drafts"][0]["media_type"], "application/x-auto-test");
    h.post(&format!("boxes/{new_id}/assets/commit"), json!({}))
        .await;
    let gen = h.generation(new_id).await;
    let files = h.get(&format!("generations/{gen}/files")).await;
    let file = files["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["display_name"] == "résumé #1.dat")
        .unwrap();
    let output = h
        .request(
            Method::GET,
            &format!("files/{}/content", file["id"].as_str().unwrap()),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(output.status(), 200, "{output:?}");
    assert!(output.headers()["content-disposition"]
        .to_str()
        .unwrap()
        .contains("filename*=UTF-8''r%C3%A9sum%C3%A9%20%231.dat"));
    let bytes = output.bytes().await.unwrap();
    assert_eq!(bytes.len(), payload.len(), "{file}");
    assert!(bytes.as_ref() == payload);
}

#[tokio::test]
async fn asset_template_publishes_rotates_and_revokes() {
    let h = Host::new().await;
    let project = h
        .post("templates/asset-offer-feed/instantiate", json!({}))
        .await;
    let pid = project["project"]["id"].as_str().unwrap();
    let graph = h.get(&format!("projects/{pid}/graph")).await;
    let boxes = graph["boxes"].as_array().unwrap();
    let id = |app: &str| {
        boxes.iter().find(|b| b["app_id"] == app).unwrap()["id"]
            .as_str()
            .unwrap()
    };
    for b in boxes.iter().filter(|b| b["app_id"] == "publish_files") {
        h.allow(pid, b["id"].as_str().unwrap()).await;
    }
    let assets = id("asset_table");
    let mut cfg = h.get(&format!("boxes/{assets}")).await["box"]["config"].clone();
    cfg["rows"][0]["hero_asset"] = json!("test #1.bin");
    body(
        h.request(Method::PATCH, &format!("boxes/{assets}"))
            .json(&json!({"config":cfg}))
            .send()
            .await
            .unwrap(),
    )
    .await;
    let feed = boxes
        .iter()
        .find(|b| b["config"]["mode"] == "stable")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let form = Form::new().part("asset", Part::bytes(vec![1, 2, 3]).file_name("test #1.bin"));
    body(
        h.request(Method::POST, &format!("boxes/{assets}/assets?commit=true"))
            .multipart(form)
            .send()
            .await
            .unwrap(),
    )
    .await;
    let publisher = boxes
        .iter()
        .find(|b| b["config"]["mode"] == "directory")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    h.generation(assets).await;
    h.post(&format!("boxes/{publisher}/runs"), json!({})).await;
    h.generation(publisher).await;
    let preview = h
        .post(
            &format!("boxes/{}/preview", id("transform_data")),
            json!({"mode":"collection","expression":"."}),
        )
        .await;
    assert!(
        preview["input_preview"]["pub"]["table.json"]["rows"].is_array(),
        "{preview}"
    );
    for b in boxes {
        h.generation(b["id"].as_str().unwrap()).await;
    }
    let caps = h.get(&format!("boxes/{feed}/capabilities")).await;
    let cap = &caps["capabilities"][0];
    let url = format!("{}/offers.json", cap["url"].as_str().unwrap());
    let feed_body = body(h.client.get(&url).send().await.unwrap()).await;
    assert_eq!(feed_body["offers"].as_array().unwrap().len(), 2);
    let asset_url = feed_body["offers"][0]["asset_url"].as_str().unwrap();
    assert_eq!(
        h.client
            .get(asset_url)
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap()
            .as_ref(),
        &[1, 2, 3]
    );
    assert!(feed_body["offers"][1]["asset_url"].is_null());
    let rotated = h
        .post(
            &format!("capabilities/{}/rotate", cap["id"].as_str().unwrap()),
            json!({}),
        )
        .await;
    assert_eq!(h.client.get(&url).send().await.unwrap().status(), 404);
    let url = format!("{}/offers.json", rotated["url"].as_str().unwrap());
    assert_eq!(
        body(h.client.get(&url).send().await.unwrap()).await,
        feed_body
    );
    h.post(
        &format!(
            "capabilities/{}/revoke",
            rotated["capability_id"].as_str().unwrap()
        ),
        json!({}),
    )
    .await;
    assert_eq!(h.client.get(&url).send().await.unwrap().status(), 404);
}
