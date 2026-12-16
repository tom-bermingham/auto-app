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
        let dir = tempfile::tempdir().unwrap();
        let addr = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_auto"))
            .env_clear()
            .env("AUTO_ADMIN_PASSWORD", "test-only-password")
            .arg("--data-dir")
            .arg(dir.path())
            .args([
                "serve",
                "--listen",
                &addr.to_string(),
                "--seed-starter=false",
            ])
            .spawn()
            .unwrap();
        let mut host = Self {
            child,
            _dir: dir,
            url: format!("http://{addr}"),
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
                if host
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
    let accepted = body(submit().send().await.unwrap()).await;
    assert_eq!(accepted["execution_id"], waiting["waiting_execution_id"]);
    h.generation(review).await;
    assert_eq!(h.client.get(&file).send().await.unwrap().status(), 404);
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
async fn public_form_upload_range_and_idempotent_run() {
    let h = Host::new().await;
    let project = h.post("projects", json!({"name":"Forms"})).await;
    let pid = project["project"]["id"].as_str().unwrap();
    let b=h.post(&format!("projects/{pid}/boxes"),json!({"app_id":"input_form","config":{"fields":[{"name":"title","type":"text","required":true}]}})).await;
    let id = b["box"]["id"].as_str().unwrap();
    let cap = h
        .post(
            &format!("boxes/{id}/capabilities"),
            json!({"kind":"public_form","max_uses":1}),
        )
        .await;
    let url = format!("{}/submit", cap["url"].as_str().unwrap());
    let submit = || {
        h.client.post(&url).multipart(
            Form::new().text("title", "Testing").part(
                "file",
                Part::bytes(b"abcdefg".to_vec())
                    .file_name("example.html")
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
