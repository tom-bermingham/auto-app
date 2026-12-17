use async_trait::async_trait;
use auto_apps::{build_app_registry, ssrf::validate_url_static};
use auto_core::{
    app_contract::*,
    fs_store::{FileStore, StagingArea},
    model::{CapabilityKind, FileRecord, TriggerCause},
    vault::{sha256_hex, SecretRedactor},
    CoreConfig,
};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::{mpsc, oneshot},
};

struct Mock;
#[async_trait]
impl SecretResolver for Mock {
    async fn resolve(&self, _: &str) -> Result<String, AppError> {
        Ok("vault-secret".into())
    }
}
#[async_trait]
impl CapabilityProvider for Mock {
    async fn ensure_active_publish_capability(
        &self,
        _: CapabilityKind,
        _: Option<i64>,
        _: Option<i64>,
    ) -> Result<ProvisionedCapability, AppError> {
        Ok(ProvisionedCapability {
            capability_id: "cap".into(),
            token_plaintext: "secret-token".into(),
            public_base_url: "https://example.org/p/secret-token".into(),
        })
    }
}
struct Fixture {
    _tmp: tempfile::TempDir,
    store: Arc<FileStore>,
    staging: StagingArea,
    config: CoreConfig,
    trigger: TriggerMeta,
    inputs: Vec<InputFileHandle>,
    allow: Vec<String>,
}
impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let config = CoreConfig::default();
        let store = Arc::new(
            FileStore::open(tmp.path().into(), config.durability, 16 * 1024 * 1024).unwrap(),
        );
        let staging = store
            .create_staging(&ulid::Ulid::new().to_string())
            .unwrap();
        Self {
            _tmp: tmp,
            store,
            staging,
            config,
            trigger: TriggerMeta {
                trigger_id: "trigger".into(),
                cause: TriggerCause::Manual,
                trace_id: "trace".into(),
                payload: None,
                scheduled_at_ms: None,
            },
            inputs: vec![],
            allow: vec!["127.0.0.1".into()],
        }
    }
    fn add(&mut self, name: &str, media: &str, bytes: &[u8]) {
        let path = self.store.root().join(name);
        std::fs::write(&path, bytes).unwrap();
        self.inputs.push(InputFileHandle {
            edge_id: "edge".into(),
            edge_alias: "docs".into(),
            port_alias: "in".into(),
            source_generation_id: "g".into(),
            abs_path: path,
            file: FileRecord {
                id: "file".into(),
                generation_id: "g".into(),
                box_id: "b".into(),
                ordinal: 0,
                display_name: name.into(),
                media_type: media.into(),
                byte_size: bytes.len() as i64,
                sha256: sha256_hex(bytes),
                rel_path: name.into(),
                meta_json: None,
            },
        })
    }
    fn context<'a>(
        &'a mut self,
        cfg: &'a Value,
    ) -> (ExecutionContext<'a>, mpsc::Receiver<StreamEvent>) {
        let (tx, rx) = mpsc::channel(100);
        (
            ExecutionContext {
                dispatch: None,
                project_id: "project",
                box_id: "box",
                execution_id: "execution",
                attempt_id: "attempt",
                config: cfg,
                inputs: &self.inputs,
                previous_generation_files: &[],
                asset_drafts: &[],
                trigger: &self.trigger,
                secrets: Arc::new(Mock),
                redactor: Arc::new(SecretRedactor::new()),
                capabilities: Arc::new(Mock),
                file_store: self.store.clone(),
                staging: &mut self.staging,
                stream: AttemptStreamTx::new(tx),
                cancel: Default::default(),
                public_url: "",
                http_allowlist: &self.allow,
                core_config: &self.config,
                cache_lookup: Arc::new(|_| None),
            },
            rx,
        )
    }
    fn text(&self, out: &AppOutput, index: usize) -> String {
        std::fs::read_to_string(
            self.staging
                .dir()
                .join(&out.staged_files[index].staging_rel_name),
        )
        .unwrap()
    }
}

// The server withholds the second half until the test observes a live event.
async fn mock(
    headers: &str,
    first: &str,
    last: &str,
) -> (String, oneshot::Sender<()>, oneshot::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (go, wait) = oneshot::channel();
    let (send, request) = oneshot::channel();
    let response = format!("HTTP/1.1 {headers}\r\nConnection: close\r\n\r\n{first}");
    let last = last.to_owned();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut req = Vec::new();
        loop {
            if socket.read_buf(&mut req).await.unwrap() == 0 {
                return;
            }
            if let Some(i) = req.windows(4).position(|v| v == b"\r\n\r\n") {
                let len = String::from_utf8_lossy(&req[..i])
                    .to_lowercase()
                    .lines()
                    .find_map(|s| s.strip_prefix("content-length: ")?.parse::<usize>().ok())
                    .unwrap_or_default();
                if req.len() >= i + 4 + len {
                    break;
                }
            }
        }
        let _ = send.send(String::from_utf8(req).unwrap());
        if let Some(pos) = response.find('🦀') {
            socket
                .write_all(&response.as_bytes()[..pos + 1])
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
            socket
                .write_all(&response.as_bytes()[pos + 1..])
                .await
                .unwrap();
        } else {
            socket.write_all(response.as_bytes()).await.unwrap()
        }
        let _ = wait.await;
        let _ = socket.write_all(last.as_bytes()).await;
    });
    (url, go, request)
}
const SSE: &str = "200 OK\r\nContent-Type: text/event-stream";
const JSON: &str = "200 OK\r\nContent-Type: application/json";

#[tokio::test]
async fn streams_before_completion_and_normalizes_sources() {
    for (provider,first,last) in [
        ("openai",r#"{"type":"response.output_text.delta","delta":"🦀"}"#,
            "data: {\"type\":\"response.output_text.annotation.added\",\"annotation\":{\"url\":\"https://example.org/a\"}}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":13,\"output_tokens\":2}}}\n\n"),
        ("anthropic",r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"🦀"}}"#,
            "data:{\"type\":\"content_block_delta\",\"delta\":{\"citation\":{\"url\":\"https://example.org/a\"}}}\n\ndata:{\"type\":\"message_delta\",\"usage\":{\"input_tokens\":13,\"output_tokens\":2}}\n\ndata:{\"type\":\"message_stop\"}\n\n"),
        ("xai",r#"{"choices":[{"delta":{"content":"🦀"}}]}"#,
            "data:{\"citations\":[\"https://example.org/a\",\"https://example.org/a\"],\"usage\":{\"prompt_tokens\":13,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n"),
        ("perplexity",r#"{"choices":[{"delta":{"content":"🦀"}}]}"#,
            "data:{\"search_results\":[{\"url\":\"https://example.org/a\"}],\"usage\":{\"prompt_tokens\":13,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n")
    ]{
        let (url,go,request)=mock(SSE,&format!(": keepalive\r\ndata:{first}\r\n\r\n"),last).await;
        let cfg=json!({"provider":provider,"base_url":url,"query_template":"crabs","cache_ttl_seconds":30});
        let mut f=Fixture::new();
        let (mut ctx,mut rx)=f.context(&cfg);
        let app=build_app_registry().get("ai_search").unwrap();
        let observe=async{
            assert_eq!(rx.recv().await.unwrap().kind,StreamChunkKind::SearchQuery);
            let delta=rx.recv().await.unwrap();
            assert_eq!((delta.kind,delta.text.as_str()),(StreamChunkKind::TokenDelta,"🦀"));
            go.send(()).unwrap();
            assert_eq!(rx.recv().await.unwrap().kind,StreamChunkKind::SearchUrl);
        };
        let (out,_)=tokio::time::timeout(Duration::from_secs(5),async{tokio::join!(app.execute(&mut ctx),observe)}).await.unwrap();
        let out=out.unwrap();
        assert!(request.await.unwrap().contains("\"stream\":true"));
        assert_eq!((out.ai.tokens_in,out.ai.tokens_out),(13,2));
        assert_eq!(out.staged_files.len(),3);
        assert!(f.text(&out,1).contains("🦀"));
        let sources:Value=serde_json::from_str(&f.text(&out,2)).unwrap();
        assert_eq!(sources.as_array().unwrap().len(),1);
        assert_eq!(sources[0]["domain"],"example.org");
    }
}

#[tokio::test]
async fn prompt_pdf_selection_and_cache_identity() {
    for provider in ["anthropic", "openai", "openai_compatible", "xai"] {
        let (url,go,request)=mock(SSE,if provider=="anthropic"{
            "data:{\"type\":\"content_block_delta\",\"delta\":{\"text\":\"hello\"}}\n\ndata:{\"type\":\"message_stop\"}\n\n"
        }else{"data:{\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\ndata:[DONE]\n\n"},"").await;
        drop(go);
        let mut f = Fixture::new();
        f.add("report.pdf", "application/pdf", b"%PDF");
        f.add("private.txt", "text/plain", b"private-data");
        let mut cfg = json!({"provider":provider,"base_url":url,"user_prompt_template":"summarize","attach_inputs":"selected_files","selected_files":["report.pdf"],"cache_ttl_seconds":15});
        let app = build_app_registry().get("ai_prompt").unwrap();
        let out = app.execute(&mut f.context(&cfg).0).await.unwrap();
        let sent = request.await.unwrap();
        assert!(sent.contains("JVBERg==") && !sent.contains("private-data"));
        assert!(sent.contains(if provider == "anthropic" {
            "\"document\""
        } else {
            "\"file_data\""
        }));
        assert_eq!(f.text(&out, 0), "hello");
        let key = out.cache_write.unwrap().0;
        let mut file = f.inputs[0].file.clone();
        let staged = &out.staged_files[0];
        file.display_name = staged.display_name.clone();
        file.media_type = staged.media_type.clone();
        file.byte_size = 5;
        file.sha256 = staged.sha256.clone();
        let path = f.staging.dir().join(&staged.staging_rel_name);
        let (mut ctx, _) = f.context(&cfg);
        ctx.cache_lookup = Arc::new(move |k| {
            assert_eq!(k, key);
            Some(vec![(file.clone(), path.clone())])
        });
        let hit = app.execute(&mut ctx).await.unwrap();
        assert!(hit.ai.cache_hit);
        assert_eq!(hit.ai.cost_microusd, 0);
        drop(ctx);
        let old = out_key(&app, &mut f, &cfg).await;
        for (field, value) in [
            ("temperature", json!(0.9)),
            ("output_filename", json!("new.md")),
            ("base_url", json!("https://example.com")),
            ("max_output_tokens", json!(42)),
        ] {
            let original = cfg.clone();
            cfg[field] = value;
            assert_ne!(old, out_key(&app, &mut f, &cfg).await);
            cfg = original;
        }
    }
}

async fn out_key(app: &Arc<dyn BoxApp>, f: &mut Fixture, cfg: &Value) -> String {
    let (mut ctx, _) = f.context(cfg);
    let key = Arc::new(std::sync::Mutex::new(String::new()));
    let captured = key.clone();
    ctx.cache_lookup = Arc::new(move |k| {
        *captured.lock().unwrap() = k.into();
        None
    });
    ctx.cancel.cancel();
    assert!(matches!(
        app.execute(&mut ctx).await,
        Err(AppError::Cancelled)
    ));
    let value = key.lock().unwrap().clone();
    assert!(!value.is_empty());
    value
}

#[tokio::test]
async fn search_filters_and_json_providers() {
    for provider in ["exa", "tavily"] {
        let (url,go,request)=mock(JSON,r#"{"results":[{"url":"https://blocked.test/a"},{"url":"https://example.org/a","title":"A"},{"url":"https://example.org/b"}]}"#,"").await;
        drop(go);
        let mut f = Fixture::new();
        let mut cfg = json!({"provider":provider,"query_template":"crab","max_sources":1,"include_domains":["example.org"],"base_url":url,"cache_ttl_seconds":60});
        let app = build_app_registry().get("ai_search").unwrap();
        let out = app.execute(&mut f.context(&cfg).0).await.unwrap();
        assert!(request.await.unwrap().contains("example.org"));
        assert!(f.text(&out, 2).contains("example.org/a"));
        assert!(!f.text(&out, 2).contains("blocked.test"));
        cfg["exclude_domains"] = json!(["other.org"]);
        assert_ne!(
            out.cache_write.unwrap().0,
            out_key(&app, &mut f, &cfg).await
        );
    }
}

#[tokio::test]
async fn malformed_incomplete_schema_and_http_errors_never_commit() {
    for (header, body, code) in [
        (SSE, "data: {broken}\n\n", "ai_response"),
        (
            SSE,
            "data:{\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n",
            "ai_interrupted",
        ),
        (
            JSON,
            r#"{"choices":[{"message":{"content":"{\"x\":42}"}}]}"#,
            "schema_validation_failed",
        ),
        ("401 Unauthorized", "vault-secret", "ai_http_401"),
        (
            "429 Too Many Requests\r\nRetry-After: 125",
            "vault-secret",
            "ai_http_429",
        ),
    ] {
        let (url, go, _) = mock(header, body, "").await;
        drop(go);
        let cfg = json!({"base_url":url,"user_prompt_template":"test","output_mode":"json_schema","output_schema":{"type":"object","required":["y"]}});
        let mut f = Fixture::new();
        let err = build_app_registry()
            .get("ai_prompt")
            .unwrap()
            .execute(&mut f.context(&cfg).0)
            .await
            .unwrap_err();
        assert_eq!(err.code(), code);
        assert!(!err.to_string().contains("vault-secret"));
        if code == "ai_http_429" {
            assert!(matches!(
                err,
                AppError::Transient {
                    retry_after_ms: Some(60000),
                    ..
                }
            ))
        }
        assert_eq!(std::fs::read_dir(f.staging.dir()).unwrap().count(), 0);
    }
}

#[tokio::test]
async fn fetch_rejects_private_addresses_and_credentials_in_logs() {
    for url in [
        "http://127.1",
        "http://[::ffff:127.0.0.1]",
        "http://169.254.169.254",
        "http://[fc00::1]",
        "http://10.1.2.3",
    ] {
        assert!(validate_url_static(url, &[]).is_err())
    }
    assert!(validate_url_static("http://127.0.0.1:8080", &["127.0.0.1:80".into()]).is_err());
    assert!(validate_url_static("http://10.1.2.3", &["10.1.0.0/16".into()]).is_ok());
    for (headers, expected) in [
        (
            "302 Found\r\nLocation: http://169.254.169.254/",
            "validation_error",
        ),
        ("503 Service Unavailable", "http_503"),
        ("200 OK\r\nContent-Length: 100", "http_stream_error"),
    ] {
        let (url, go, request) = mock(headers, "vault-secret", "").await;
        drop(go);
        let cfg = json!({"url_template":format!("{url}/?token=private-token"),"method":"POST","headers":[{"name":"x-api-key","value":"{{secret.KEY}}"}]});
        let mut f = Fixture::new();
        let (mut ctx, mut events) = f.context(&cfg);
        let err = build_app_registry()
            .get("fetch_data")
            .unwrap()
            .execute(&mut ctx)
            .await
            .unwrap_err();
        assert!(request.await.unwrap().contains("vault-secret"));
        assert_eq!(err.code(), expected);
        if expected != "validation_error" {
            assert!(matches!(err, AppError::Uncertain { .. }))
        }
        assert!(!err.to_string().contains("vault-secret"));
        while let Ok(e) = events.try_recv() {
            assert!(!e.text.contains("private-token") && !e.text.contains("vault-secret"))
        }
    }
}

#[tokio::test]
async fn fetch_limits_decoded_gzip_bytes() {
    use std::io::Write;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&vec![b'x'; 1024 * 1024]).unwrap();
    let compressed = encoder.finish().unwrap();
    assert!(compressed.len() < 8192);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut req = Vec::new();
        while !req.windows(4).any(|w| w == b"\r\n\r\n") {
            assert_ne!(socket.read_buf(&mut req).await.unwrap(), 0);
        }
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n",
                    compressed.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        socket.write_all(&compressed).await.unwrap();
    });
    let mut f = Fixture::new();
    let cfg = json!({"url":url,"max_bytes":8192});
    let err = build_app_registry()
        .get("fetch_data")
        .unwrap()
        .execute(&mut f.context(&cfg).0)
        .await
        .unwrap_err();
    assert!(
        matches!(err,AppError::Validation(ref msg) if msg.contains("max_bytes")),
        "{err}"
    );
    server.await.unwrap();
}

#[tokio::test]
async fn publisher_encodes_slots_and_keeps_capability_out_of_stream() {
    let mut f = Fixture::new();
    f.add("photo.png", "image/png", b"photo");
    let cfg =
        json!({"mode":"stable","slots":[{"slot_name":"résumé #1?%","source_filter":"image/*"}]});
    let (mut ctx, mut rx) = f.context(&cfg);
    let out = build_app_registry()
        .get("publish_files")
        .unwrap()
        .execute(&mut ctx)
        .await
        .unwrap();
    assert!(f.text(&out, 0).contains("r%C3%A9sum%C3%A9%20%231%3F%25"));
    assert!(!rx.recv().await.unwrap().text.contains("secret-token"));
}

#[tokio::test]
async fn exa_synthesis_uses_separate_credentials_and_validates_schema() {
    let (search, go, _) = mock(
        JSON,
        r#"{"results":[{"url":"https://example.org","text":"evidence"}]}"#,
        "",
    )
    .await;
    drop(go);
    let (synthesis,go,request)=mock(SSE,"data: {\"choices\":[{\"delta\":{\"content\":\"{\\\"value\\\":17}\"}}],\"usage\":{\"prompt_tokens\":123,\"completion_tokens\":4}}\n\ndata:[DONE]\n\n","").await;
    drop(go);
    let cfg = json!({"provider":"exa","base_url":search,"query_template":"q","synthesis_model":"local","synthesis_base_url":synthesis,"output_schema":{"type":"object","required":["value"]}});
    let mut f = Fixture::new();
    let out = build_app_registry()
        .get("ai_search")
        .unwrap()
        .execute(&mut f.context(&cfg).0)
        .await
        .unwrap();
    let sent = request.await.unwrap();
    assert!(sent.contains("evidence") && !sent.contains("vault-secret"));
    assert_eq!(out.ai.tokens_in, 123);
    assert_eq!(
        serde_json::from_str::<Value>(&f.text(&out, 0)).unwrap()["value"],
        17
    );
}

#[tokio::test]
async fn cancel_while_waiting_for_second_delta() {
    let (url, _hold, _) = mock(
        SSE,
        "data:{\"choices\":[{\"delta\":{\"content\":\"start\"}}]}\n\n",
        "",
    )
    .await;
    let cfg = json!({"base_url":url,"user_prompt_template":"test"});
    let mut f = Fixture::new();
    let (mut ctx, mut rx) = f.context(&cfg);
    let cancel = ctx.cancel.clone();
    let app = build_app_registry().get("ai_prompt").unwrap();
    let (result, _) = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(app.execute(&mut ctx), async {
            assert_eq!(rx.recv().await.unwrap().text, "start");
            cancel.cancel()
        })
    })
    .await
    .unwrap();
    assert!(matches!(result, Err(AppError::Cancelled)));
}

#[tokio::test]
async fn fetch_opt_in_retry_status_and_byte_budget() {
    for (headers, expected) in [
        ("503 Error\r\nRetry-After: 4", "http_503"),
        ("404 Not Found", "ok"),
        ("200 OK", "validation_error"),
    ] {
        let (url, go, _) = mock(headers, "test", "").await;
        drop(go);
        let cfg = json!({"url":url,"method":"PATCH","retry_mutating":true,"allow_status_codes":[200,404],"max_bytes":if expected=="ok"{4}else{3}});
        let mut f = Fixture::new();
        let result = build_app_registry()
            .get("fetch_data")
            .unwrap()
            .execute(&mut f.context(&cfg).0)
            .await;
        match expected {
            "ok" => assert_eq!(f.text(&result.unwrap(), 0), "test"),
            "http_503" => assert!(matches!(
                result,
                Err(AppError::Transient {
                    retry_after_ms: Some(4000),
                    ..
                })
            )),
            _ => assert_eq!(result.unwrap_err().code(), expected),
        }
    }
}

#[tokio::test]
async fn native_transform_handles_joins_jsonl_and_raw_outputs() {
    let app = build_app_registry().get("transform_data").unwrap();
    let mut f = Fixture::new();
    f.add(
        "a.json",
        "application/json",
        br#"{"name":"A\u0026B","price":12.5}"#,
    );
    f.add("b.json", "application/json", br#"{"tax":1.5}"#);
    f.inputs[1].edge_alias = "rates".into();
    let cfg = json!({"mode":"collection","expression":r#".docs["a.json"] as $a | "\($a.name),\($a.price + .rates["b.json"].tax)""#,"output_format":"raw_text","output_filename":"prices.csv"});
    let out = app.execute(&mut f.context(&cfg).0).await.unwrap();
    assert_eq!(f.text(&out, 0), "A&B,14.0");
    let mut f = Fixture::new();
    f.add(
        "a.json",
        "application/json",
        br#"[true,null,18446744073709551615,{"key":"\u03bb"}]"#,
    );
    let out = app
        .execute(&mut f.context(&json!({"expression":"."})).0)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&f.text(&out, 0)).unwrap(),
        json!([true,null,u64::MAX,{"key":"λ"}])
    );
    let mut f = Fixture::new();
    f.add("a.jsonl", "application/x-ndjson", b"0\r\n\n1\n2\n");
    let cfg =
        json!({"mode":"jsonl_stream","expression":"select(.>0) | if .==1 then null else . end"});
    let out = app.execute(&mut f.context(&cfg).0).await.unwrap();
    assert_eq!(f.text(&out, 0), "null\n2\n");
    let mut f = Fixture::new();
    f.add("bad.jsonl", "application/x-ndjson", b"1\n{bad}\n");
    assert!(
        matches!(app.execute(&mut f.context(&cfg).0).await, Err(AppError::Validation(msg)) if msg.contains("line 2"))
    );
}

#[tokio::test]
async fn builtins_validate_defaults_and_preserve_empty_output_semantics() {
    let apps = build_app_registry();
    assert_eq!(apps.list_meta().len(), 8);
    for app in apps.list_meta() {
        apps.get(&app.id)
            .unwrap()
            .validate_config(&app.default_config)
            .unwrap();
    }
    let mut f = Fixture::new();
    f.add("test.jsonl", "application/x-ndjson", b"1\n2\n");
    let cfg = json!({"mode":"jsonl_stream","expression":"empty"});
    assert!(apps
        .get("transform_data")
        .unwrap()
        .execute(&mut f.context(&cfg).0)
        .await
        .unwrap()
        .staged_files
        .is_empty());
    assert!(apps
        .get("timer")
        .unwrap()
        .validate_config(&json!({"interval_seconds":i64::MAX}))
        .is_err());
    let cfg = json!({"fields":[{"name":"doc","type":"file","accept_mime":["application/pdf"],"required":true}]});
    for upload in [
        json!([]),
        json!([{"field":"doc","media_type":"image/png","data_base64":"YQ=="}]),
        json!([{"field":"doc","media_type":"application/pdf","staged_rel_path":"../other"}]),
    ] {
        f.trigger.payload = Some(json!({"uploaded_files":upload}));
        assert!(matches!(
            apps.get("input_form")
                .unwrap()
                .execute(&mut f.context(&cfg).0)
                .await,
            Err(AppError::Validation(_))
        ));
    }
}
