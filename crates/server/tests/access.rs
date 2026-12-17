//! Exercises a first boot without an administrator password over real HTTP.
use reqwest::{Client, RequestBuilder};
use serde_json::{json, Value};
use std::{
    process::{Child, Command},
    time::Duration,
};
struct Host(Child);
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
async fn send(r: RequestBuilder) -> Value {
    let r = r
        .header("Idempotency-Key", auto_core::new_ulid())
        .send()
        .await
        .unwrap();
    let url = r.url().to_string();
    let status = r.status();
    let b = r.text().await.unwrap();
    assert!(status.is_success(), "{url} returned {status}: {b}");
    if b.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(&b).unwrap()
}
#[tokio::test]
async fn local_access_and_isolation() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Host(
        Command::new(env!("CARGO_BIN_EXE_auto"))
            .env_clear()
            .arg("--data-dir")
            .arg(dir.path())
            .args([
                "serve",
                "--listen",
                "127.0.0.1:0",
                "--seed-starter=false",
                "--headless",
            ])
            .spawn()
            .unwrap(),
    );
    let control = dir.path().join("control/session.json");
    let c = Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap();
    let (url, token) = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            assert!(h.0.try_wait().unwrap().is_none());
            if let Ok(body) = std::fs::read_to_string(&control) {
                let meta: Value = serde_json::from_str(&body).unwrap();
                let url = format!("http://{}", meta["address"].as_str().unwrap());
                if c.get(format!("{url}/api/health/live")).send().await.is_ok() {
                    break (url, meta["token"].as_str().unwrap().to_owned());
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            control.metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let v2 = format!("{url}/api/v2");
    assert_eq!(c.get(&url).send().await.unwrap().status(), 404);
    assert_eq!(
        c.get(format!("{v2}/projects"))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        c.get(format!("{v2}/projects"))
            .header("Host", "invalid.example")
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let launch = send(
        c.post(format!("{v2}/bootstrap"))
            .bearer_auth(&token)
            .json(&json!({})),
    )
    .await;
    assert_eq!(
        launch["url"],
        format!("{url}/#bootstrap={}", launch["bootstrap"].as_str().unwrap())
    );
    let login = || {
        c.post(format!("{v2}/sessions"))
            .json(&json!({"bootstrap":launch["bootstrap"]}))
    };
    assert_eq!(send(login()).await["user"]["role"], "admin");
    assert_eq!(login().send().await.unwrap().status(), 401);
    let create = |name: &str| {
        c.post(format!("{url}/api/projects"))
            .bearer_auth(&token)
            .json(&json!({"name":name}))
    };
    let a = send(create("One")).await;
    let b = send(create("Two")).await;
    let pid = a["project"]["id"].as_str().unwrap();
    let graph = format!("{url}/api/projects/{pid}/graph");
    let acct = json!({"username":"may","password":"test-password-888","role":"viewer"});
    let u = send(
        c.post(format!("{v2}/users"))
            .bearer_auth(&token)
            .json(&acct),
    )
    .await;
    let login = c
        .post(format!("{v2}/sessions"))
        .json(&acct)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let cookie = login.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let csrf = login.json::<Value>().await.unwrap()["csrf_token"]
        .as_str()
        .unwrap()
        .to_string();
    let read = || c.get(&graph).header("cookie", &cookie);
    let grant = |role: Value| {
        c.put(format!("{v2}/projects/{pid}/grants"))
            .bearer_auth(&token)
            .json(&json!({"role":role,"user_id":u["id"]}))
    };
    assert_eq!(read().send().await.unwrap().status(), 403);
    send(grant(json!("viewer"))).await;
    send(read()).await;
    assert_eq!(
        c.patch(&graph)
            .json(&json!({}))
            .header("cookie", &cookie)
            .header("x-csrf-token", &csrf)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let projects = send(c.get(format!("{v2}/projects")).header("cookie", &cookie)).await;
    assert_eq!(projects["projects"].as_array().unwrap().len(), 1);
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::{
        connect_async,
        tungstenite::{client::IntoClientRequest, Message},
    };
    let endpoint = format!(
        "{}/ws/v2/projects/{pid}?after=1000000",
        url.replace("http://", "ws://")
    );
    let mut req = endpoint.clone().into_client_request().unwrap();
    req.headers_mut().insert("cookie", cookie.parse().unwrap());
    req.headers_mut().insert("origin", url.parse().unwrap());
    let (mut viewer, _) = connect_async(req).await.unwrap();
    let mut req = endpoint.clone().into_client_request().unwrap();
    req.headers_mut()
        .insert("authorization", format!("Bearer {token}").parse().unwrap());
    let (mut owner, _) = connect_async(req).await.unwrap();
    let hello = tokio::time::timeout(Duration::from_secs(3), viewer.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(hello.into_text().unwrap().contains("hello"));
    owner.next().await.unwrap().unwrap();
    viewer
        .send(Message::Text(
            json!({"type":"presence","username":"spoof","x":8,"y":3,"selection":"cell","camera":{"x":3,"y":4,"z":1.5}})
                .to_string(),
        ))
        .await
        .unwrap();
    let seen = tokio::time::timeout(Duration::from_secs(3), owner.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let event = serde_json::from_str::<Value>(&seen.into_text().unwrap()).unwrap();
    assert_eq!(event["username"], "may");
    assert_eq!(event["selection"], "cell");
    assert_eq!(event["camera"]["z"], 1.5);
    send(grant(Value::Null)).await;
    let after = tokio::time::timeout(Duration::from_secs(3), viewer.next())
        .await
        .unwrap();
    assert!(matches!(
        after,
        None | Some(Err(_)) | Some(Ok(Message::Close(_)))
    ));
    let leave = tokio::time::timeout(Duration::from_secs(3), owner.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(leave.into_text().unwrap().contains("leave"));
    assert_eq!(read().send().await.unwrap().status(), 403);
    let t = send(
        c.post(format!("{v2}/tokens"))
            .bearer_auth(&token)
            .json(&json!({"name":"One","projects":[pid],"scopes":["projects:read"]})),
    )
    .await;
    let scoped = t["token"].as_str().unwrap();
    send(c.get(&graph).bearer_auth(scoped)).await;
    let other = format!(
        "{url}/api/projects/{}/graph",
        b["project"]["id"].as_str().unwrap()
    );
    assert_eq!(
        c.get(other)
            .bearer_auth(scoped)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    send(
        c.delete(format!("{v2}/tokens/{}", t["id"].as_str().unwrap()))
            .bearer_auth(&token),
    )
    .await;
    assert_eq!(
        c.get(&graph)
            .bearer_auth(scoped)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );

    let transform = send(c.post(format!("{url}/api/projects/{pid}/boxes")).bearer_auth(&token)
        .json(&json!({"name":"Double","app_id":"transform_data","config":{"expression":".price * 2"}}))).await;
    let bid = transform["box"]["id"].as_str().unwrap();
    let cases = format!("{v2}/projects/{pid}/boxes/{bid}/tests");
    let run = |value: i64| {
        c.post(&cases)
            .bearer_auth(&token)
            .header("Idempotency-Key", "double-price")
            .json(&json!({"input":{"price":value},"expected":12}))
    };
    let r = run(6).send().await.unwrap();
    let status = r.status();
    let text = r.text().await.unwrap();
    assert!(status.is_success(), "{status} {text}");
    let good: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(good["status"], "passed");
    assert_eq!(good["value"], 12);
    let again = run(6).send().await.unwrap().error_for_status().unwrap();
    assert_eq!(again.headers()["idempotency-replayed"], "true");
    assert_eq!(again.json::<Value>().await.unwrap(), good);
    let mismatch = run(7).send().await.unwrap();
    assert_eq!(mismatch.status(), 409);
    let tests = send(
        c.get(format!("{v2}/projects/{pid}/tests"))
            .bearer_auth(&token),
    )
    .await;
    assert_eq!(tests["tests"].as_array().unwrap().len(), 1);
    let events = send(
        c.get(format!("{v2}/projects/{pid}/events?after=0"))
            .bearer_auth(&token),
    )
    .await;
    assert!(events["after_seq"].as_i64().unwrap() > 0);
    let last = events["after_seq"].as_i64().unwrap();
    let resumed = send(
        c.get(format!("{v2}/projects/{pid}/events?after={last}"))
            .bearer_auth(&token),
    )
    .await;
    assert_eq!(resumed["events"], json!([]));

    let f = send(
        c.post(format!("{url}/api/projects/{pid}/boxes"))
            .bearer_auth(&token)
            .json(&json!({"name":"Notes","app_id":"input_form","config":{"fields":[]}})),
    )
    .await;
    let links = format!(
        "{v2}/projects/{pid}/boxes/{}/links",
        f["box"]["id"].as_str().unwrap()
    );
    let issue = || {
        c.post(&links)
            .bearer_auth(&token)
            .header("Idempotency-Key", "issue-once")
            .json(&json!({"kind":"public_form"}))
    };
    let signed = issue()
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let link = signed["url"].as_str().unwrap();
    assert_eq!(c.get(link).send().await.unwrap().status(), 404);
    send(c.get(format!("{link}/schema"))).await;
    let replay = issue()
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(replay["redacted"], true);
    assert!(replay.get("url").is_none());
    send(
        c.delete(format!(
            "{links}/{}",
            signed["capability_id"].as_str().unwrap()
        ))
        .bearer_auth(&token),
    )
    .await;
    assert_eq!(
        c.get(format!("{link}/schema"))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );

    let who = format!("{v2}/users/{}", u["id"].as_str().unwrap());
    send(
        c.put(format!("{who}/password"))
            .bearer_auth(&token)
            .json(&json!({"password":"updated-private-test-password"})),
    )
    .await;
    assert_eq!(read().send().await.unwrap().status(), 401);
    assert_eq!(
        c.post(format!("{v2}/sessions"))
            .json(&acct)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    send(
        c.put(format!("{who}/role"))
            .bearer_auth(&token)
            .json(&json!({"role":"operator"})),
    )
    .await;
    send(c.delete(&who).bearer_auth(&token)).await;
    let changed = || {
        c.post(format!("{v2}/sessions"))
            .json(&json!({"username":"may","password":"updated-private-test-password"}))
    };
    assert_eq!(changed().send().await.unwrap().status(), 401);
    send(
        c.post(format!("{who}/enable"))
            .bearer_auth(&token)
            .json(&json!({})),
    )
    .await;
    assert_eq!(send(changed()).await["user"]["role"], "operator");
}
