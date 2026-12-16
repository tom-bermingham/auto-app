use auto_apps::build_app_registry;
use auto_core::{
    db::{queries as q, Database},
    engine::{Engine, RunRequest},
    error::{CoreError, CoreResult},
    fs_store::FileStore,
    model::{AssetDraft, EdgeKind, Execution, ExecutionState::*, FanInPolicy, TriggerCause},
    now_ms, portable, recovery, vault::Vault, CoreConfig,
};
use serde_json::{json, Value};
use std::{fs, sync::Arc, time::Duration};

struct Host {
    engine: Arc<Engine>,
    project: String,
    dir: tempfile::TempDir,
}

impl Host {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = CoreConfig {
            data_dir: dir.path().to_owned(),
            disk_reserve_bytes: 0,
            disk_reserve_pct: 0.,
            http_allowlist:vec!["127.0.0.1".into()],
            public_url: "https://example.test".into(),
            ..Default::default()
        };
        let db = Database::open(dir.path(), config.durability, 32, 50).unwrap();
        let project = db.write_blocking(|c| q::create_project(c,"Test","test",None)).unwrap().id;
        let store = FileStore::open(dir.path().into(), config.durability, 1<<20).unwrap();
        let apps = build_app_registry();
        assert_eq!(apps.list_meta().len(), 8);
        let engine = Engine::new(config, db, Arc::new(store), Vault::from_raw_key([7;32],1), apps);
        Self {engine,project,dir}
    }

    fn node(&self, app: &'static str, config: Value) -> String {
        let p = self.project.clone();
        self.engine.db.write_blocking(move |c| {
            Ok(q::create_box(c,&p,app,app,1,&config,0.,0.,FanInPolicy::Fifo)?.0.id)
        }).unwrap()
    }

    fn connect(&self, from:&str,to:&str,alias:&'static str,kind:EdgeKind) -> CoreResult<()> {
        let (p,a,b)=(self.project.clone(),from.to_owned(),to.to_owned());
        self.engine.db.write_blocking(move |c| {
            let (out,input) = if kind==EdgeKind::Trigger {("tick","trigger")} else {("out","in")};
            q::create_edge(c,&p,&a,out,&b,input,kind,Some(alias),None,None)?;
            Ok(())
        })
    }

    fn edge(&self, from:&str,to:&str,alias:&'static str) {
        self.connect(from,to,alias,EdgeKind::Data).unwrap();
    }

    fn executions(&self, id:&str) -> Vec<Execution> {
        self.engine.db.read(|c| q::list_box_executions(c,id,100)).unwrap()
            .into_iter().map(|(e,_)|e).collect()
    }

    async fn wait(&self,id:&str,state:auto_core::model::ExecutionState,count:usize)->Execution {
        let deadline=tokio::time::Instant::now()+Duration::from_secs(5);
        loop {
            let rows=self.executions(id);
            if let Some(e)=rows.iter().filter(|e| e.state==state).nth(count-1) {return e.clone();}
            assert!(tokio::time::Instant::now()<deadline,"waiting for {count} {state:?} in {id}: {rows:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn generation(&self,id:&str)->String {
        self.engine.db.read(|c|q::get_box(c,id)).unwrap().unwrap().current_generation_id.unwrap()
    }

    fn bytes(&self,id:&str,name:&str)->Vec<u8> {
        let gid=self.generation(id);
        let files=self.engine.db.read(|c|q::list_generation_files(c,&gid)).unwrap();
        let file=files.iter().find(|f|f.display_name==name).unwrap_or_else(||panic!("{name} absent: {files:?}"));
        fs::read(self.engine.fs_store.resolve_rel(&file.rel_path)).unwrap()
    }

    fn document(&self,id:&str,name:&str)->Value {
        serde_json::from_slice(&self.bytes(id,name)).unwrap()
    }

    fn count(&self,sql:&str)->i64 {
        self.engine.db.read(|c|Ok(c.query_row(sql,[],|r|r.get(0))?)).unwrap()
    }

    fn sql(&self,sql:&'static str) {
        self.engine.db.write_blocking(move|c|{c.execute_batch(sql)?; Ok(())}).unwrap()
    }
}

fn request(id:&str, values:Value)->RunRequest {
    RunRequest {box_id:id.into(), actor_user_id:None,idempotency_key:None,expected_config_rev:None,
        cause:TriggerCause::Manual,form_payload:(!values.is_null()).then(||json!({"values":values}))}
}

#[tokio::test]
async fn concurrent_admission_and_replayed_outbox_are_idempotent() {
    let h=Host::new();
    let a=h.node("input_form",json!({}));
    let b=h.node("transform_data",json!({"expression":".values.n * 2"}));
    h.edge(&a,&b,"form");
    assert!(matches!(h.engine.run_box(request(&b,Value::Null)).await,Err(CoreError::Validation(_))));
    assert_eq!(h.count("SELECT count(*) FROM executions"),0);
    let mut req=request(&a,json!({"n":21}));
    req.idempotency_key=Some("one".into());
    let (x,y)=tokio::join!(h.engine.run_box(req.clone()),h.engine.run_box(req));
    let (x,y)=(x.unwrap(),y.unwrap());
    assert_eq!(x.execution_id,y.execution_id);
    assert_ne!(x.deduplicated,y.deduplicated);
    h.wait(&b,Succeeded,1).await;
    assert_eq!(h.document(&b,"output.json"),42);
    h.sql("UPDATE outbox SET state='pending'");
    h.engine.deliver_pending_outbox().await.unwrap();
    assert_eq!(h.executions(&b).len(),1);
    assert_eq!(h.count("SELECT count(*) FROM outbox WHERE state='delivered'"),1);
}

#[tokio::test]
async fn human_review_pins_input_and_retry_uses_old_config() {
    let h=Host::new();
    let src=h.node("input_form",json!({}));
    let review=h.node("input_form",json!({"passthrough_upstream":false}));
    let out=h.node("transform_data",json!({"expression":".values.answer"}));
    h.edge(&src,&review,"source");
    h.edge(&review,&out,"decision");
    h.engine.run_box(request(&src,json!({"n":1}))).await.unwrap();
    let first=h.wait(&review,WaitingHuman,1).await;
    let old=h.generation(&src);
    assert!(h.executions(&out).is_empty());
    h.engine.run_box(request(&src,json!({"n":2}))).await.unwrap();
    h.wait(&review,WaitingHuman,2).await;
    let second=h.executions(&review).into_iter().find(|e|e.id!=first.id).unwrap();
    h.engine.cancel_execution(&second.id,None).await.unwrap();
    assert!(h.engine.submit_hitl_execution(&second.id,json!({"values":{}}),None).await.is_err());
    let pinned=h.engine.db.read(|c|q::list_execution_inputs(c,&first.id)).unwrap();
    assert_eq!(pinned[0].source_generation_id,old);
    h.engine.submit_hitl_execution(&first.id,json!({"values":{"answer":"yes"}}),None).await.unwrap();
    let prior=h.wait(&out,Succeeded,1).await;
    let id=out.clone();
    h.engine.db.write(move |c|q::update_box_config(c,&id,Some(1),&json!({"expression":"false"}),None,None,None)).await.unwrap();
    h.engine.retry_exact_inputs(&prior.id,None).await.unwrap();
    h.wait(&out,Succeeded,2).await;
    assert_eq!(h.document(&out,"output.json"),"yes");
    assert_eq!(h.executions(&src).len(),2);
    assert_eq!(h.count("SELECT count(*) FROM file_pins WHERE holder_kind='execution'"),0);
}

#[tokio::test]
async fn asset_batch_publishes_private_metadata_and_bundle_round_trips() {
    let h=Host::new();
    let a=h.node("asset_table",json!({"columns":[{"name":"image","type":"file_ref"}],"rows":[{"image":"car.bin"}]}));
    let p=h.node("publish_files",json!({"mode":"directory","exclude_filter":"table.json","passthrough_files":"table.json"}));
    h.edge(&a,&p,"assets");
    let store=&h.engine.fs_store;
    let (id,rel_path,mut writer)=store.begin_draft_file(&a,"car.bin",Some("application/x-car")).unwrap();
    writer.write_chunk(&[0,255,42]).unwrap();
    let f=writer.finish().unwrap();
    let draft=AssetDraft{id,box_id:a.clone(),display_name:f.display_name,op:"upsert".into(),media_type:f.media_type,
        byte_size:f.byte_size as i64,sha256:f.sha256,rel_path,meta_json:None,uploaded_by:None,created_at:now_ms()};
    h.engine.db.write(move|c|q::upsert_asset_draft(c,&draft)).await.unwrap();
    assert_eq!(h.count("SELECT count(*) FROM executions"),0);
    h.engine.run_box(request(&a,Value::Null)).await.unwrap();
    h.wait(&p,Succeeded,1).await;
    assert_eq!(h.count("SELECT count(*) FROM asset_drafts"),0);
    assert_eq!(h.bytes(&p,"car.bin"),[0,255,42]);
    assert_eq!(h.bytes(&p,"table.json"),h.bytes(&a,"table.json"));
    let manifest=h.document(&p,"manifest.json");
    let caps=h.engine.db.read(|c|q::list_box_capabilities(c,&p)).unwrap();
    let cap=&caps[0];
    let token=h.engine.vault.decrypt_string(&cap.token_ciphertext,&cap.token_nonce).unwrap();
    assert_eq!(manifest["files"]["car.bin"]["url"],format!("https://example.test/p/{token}/car.bin"));
    assert_eq!(cap.slots["car.bin"].generation_id,h.generation(&p));
    assert!(!cap.slots.contains_key("table.json"));
    h.engine.run_box(request(&a,Value::Null)).await.unwrap();
    h.wait(&p,Succeeded,2).await;
    assert_eq!(h.bytes(&p,"car.bin"),[0,255,42]);
    assert_eq!(h.document(&p,"manifest.json")["base_url"],manifest["base_url"]);
    let path=h.dir.path().join("flow.auto.tar.zst");
    let db=&h.engine.db;
    portable::export_project_bundle(db,store,&h.project,&path).unwrap();
    assert!(portable::import_project_bundle_limited(db,store,&path,None,2).await.is_err());
    assert_eq!(h.count("SELECT count(*) FROM projects"),1);
    let copy=portable::import_project_bundle(db,store,&path,None).await.unwrap();
    let boxes=db.read(|c|q::list_boxes(c,&copy.id)).unwrap();
    let asset=boxes.iter().find(|b|b.app_id=="asset_table").unwrap();
    let drafts=db.read(|c|q::list_asset_drafts(c,&asset.id)).unwrap();
    assert_eq!(drafts[0].media_type,"application/x-car");
    assert_eq!(fs::read(store.resolve_rel(&drafts[0].rel_path)).unwrap(),[0,255,42]);
    assert_eq!(db.read(|c|q::list_edges(c,&copy.id)).unwrap().len(),1);
}

#[tokio::test]
async fn mixed_cycles_rollback_and_timer_replay_deduplicates() {
    let h=Host::new();
    let timer=h.node("timer",json!({"interval_seconds":3600,"misfire_policy":"bounded_replay","max_replay":2}));
    let a=h.node("asset_table",json!({}));
    let b=h.node("transform_data",json!({"expression":"."}));
    h.connect(&timer,&a,"signal",EdgeKind::Trigger).unwrap();
    h.edge(&a,&b,"assets");
    assert!(matches!(h.connect(&b,&timer,"back",EdgeKind::Data),Err(CoreError::CycleDetected(_))));
    assert!(matches!(h.connect(&b,&b,"self",EdgeKind::Data),Err(CoreError::CycleDetected(_))));
    assert_eq!(h.count("SELECT count(*) FROM edges"),2);
    let cursor=h.count("SELECT next_due_ms FROM timer_schedules");
    h.engine.run_box(request(&timer,Value::Null)).await.unwrap();
    h.wait(&b,Succeeded,1).await;
    assert_eq!(h.count("SELECT next_due_ms FROM timer_schedules"),cursor);
    assert_eq!(h.count("SELECT count(*) FROM timer_ticks"),0);
    h.sql("UPDATE timer_schedules SET next_due_ms=next_due_ms-4*interval_ms");
    h.engine.start_background_services();
    h.wait(&b,Succeeded,3).await;
    assert_eq!(h.count("SELECT count(*) FROM timer_ticks"),2);
    assert_eq!(h.count("SELECT sum(missed_count) FROM timer_ticks"),2);
    h.sql("UPDATE timer_schedules SET next_due_ms=next_due_ms-2*interval_ms");
    h.engine.wake_timers();
    tokio::time::timeout(Duration::from_secs(3),async {
        while h.count("SELECT next_due_ms FROM timer_schedules")!=cursor {tokio::task::yield_now().await;}
    }).await.unwrap();
    assert_eq!(h.executions(&timer).len(),3);
    h.engine.shutdown(Duration::from_secs(1)).await;
}

#[tokio::test]
async fn backup_restore_verifies_complete_inventory_and_pauses() {
    let h=Host::new();
    let src=h.node("input_form",json!({}));
    h.engine.run_box(request(&src,json!({"ok":true}))).await.unwrap();
    h.wait(&src,Succeeded,1).await;
    let root=h.dir.path();
    let dest=root.join("backup");
    let restored=root.join("restored");
    let barrier=h.engine.gc_barrier();
    let mut inventory=recovery::create_online_backup(&h.engine.db,&h.engine.fs_store,&barrier,&dest).await.unwrap();
    assert_eq!(h.count("SELECT count(*) FROM file_pins WHERE holder_kind='backup'"),0);
    assert_eq!(inventory.generations.len(),1);
    recovery::restore_backup(&dest,&restored).unwrap();
    let db=Database::open(&restored,h.engine.config.durability,32,50).unwrap();
    assert!(db.read(q::is_restored_paused).unwrap());
    recovery::resume_restored_host(&restored).unwrap();
    assert!(!db.read(q::is_restored_paused).unwrap());
    inventory.generations.clear();
    fs::write(dest.join("backup_manifest.json"),serde_json::to_vec(&inventory).unwrap()).unwrap();
    let bad=root.join("invalid");
    assert!(recovery::restore_backup(&dest,&bad).is_err());
    assert!(!bad.exists());
}

#[tokio::test]
async fn fetch_search_prompt_pipeline_uses_vault_and_reuses_cached_generations() {
    use axum::{routing::get, Router};
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url=format!("http://{}",listener.local_addr().unwrap());
    let app=Router::new().route("/feed",get(||async {axum::Json(json!({"n":5}))}))
        .fallback(|headers:axum::http::HeaderMap|async move {
            assert_eq!(headers["authorization"],"Bearer fake-test-key");
            ([("content-type","text/event-stream")],"data: {\"choices\":[{\"delta\":{\"content\":\"processed\"}}]}\n\ndata: [DONE]\n\n")
        });
    let server=tokio::spawn(async move {axum::serve(listener,app).await.unwrap()});
    let h=Host::new();
    let (cipher,nonce)=h.engine.vault.encrypt_string("fake-test-key").unwrap();
    h.engine.db.write(move|c|q::upsert_secret(c,None,"KEY",&cipher,&nonce,1)).await.unwrap();
    let fetch=h.node("fetch_data",json!({"url":format!("{url}/feed"),"method":"GET"}));
    let search=h.node("ai_search",json!({"provider":"xai","api_key_secret":"KEY","query_template":"find","base_url":url,"cache_ttl_seconds":60}));
    let prompt=h.node("ai_prompt",json!({"provider":"openai_compatible","api_key_secret":"KEY","base_url":url,"user_prompt_template":"summarize","cache_ttl_seconds":60,"output_filename":"summary.md"}));
    h.edge(&fetch,&search,"feed");
    h.edge(&search,&prompt,"web");
    h.engine.run_box(request(&fetch,Value::Null)).await.unwrap();
    h.wait(&fetch,Succeeded,1).await;
    h.wait(&search,Succeeded,1).await;
    h.wait(&prompt,Succeeded,1).await;
    assert_eq!(h.bytes(&prompt,"summary.md"),b"processed");
    server.abort();
    h.engine.run_box(request(&search,Value::Null)).await.unwrap();
    h.wait(&search,Succeeded,2).await;
    h.wait(&prompt,Succeeded,2).await;
    assert_eq!(h.count("SELECT count(*) FROM attempts WHERE cache_hit=1"),2);
    assert_eq!(h.executions(&fetch).len(),1);
}

#[tokio::test]
async fn fifo_and_coalesced_joins_retain_the_correct_event_generations() {
    let h=Host::new();
    let a=h.node("input_form",json!({}));
    let b=h.node("input_form",json!({}));
    let cfg=json!({"mode":"collection","expression":r#".left["input.json"].n + .right["input.json"].n"#});
    let fifo=h.node("transform_data",cfg.clone());
    let latest=h.node("transform_data",cfg.clone());
    let id=latest.clone();
    h.engine.db.write(move|c|q::update_box_config(c,&id,None,&cfg,None,Some(FanInPolicy::Coalesce),None)).await.unwrap();
    for dst in [&fifo,&latest] {
        h.edge(&a,dst,"left");
        h.edge(&b,dst,"right");
    }
    h.engine.run_box(request(&a,json!({"n":1}))).await.unwrap();
    let first=h.wait(&fifo,WaitingInputs,1).await;
    h.wait(&latest,WaitingInputs,1).await;
    let old=h.generation(&a);
    h.engine.run_box(request(&a,json!({"n":2}))).await.unwrap();
    h.wait(&fifo,WaitingInputs,2).await;
    h.wait(&latest,Cancelled,1).await;
    h.sql("UPDATE generations SET created_at=0");
    assert_eq!(h.engine.run_gc_pass().await.unwrap(),0);
    h.engine.run_box(request(&b,json!({"n":40}))).await.unwrap();
    h.wait(&fifo,Succeeded,3).await;
    h.wait(&latest,Succeeded,1).await;
    assert_eq!(h.document(&latest,"output.json"),42);
    assert_eq!(h.executions(&latest).iter().filter(|e|e.state==Cancelled).count(),2);
    let inputs=h.engine.db.read(|c|q::list_execution_inputs(c,&first.id)).unwrap();
    assert_eq!(inputs[0].source_generation_id,old);
    assert_eq!(inputs[1].edge_alias,"right");
    h.sql("UPDATE outbox SET state='pending' WHERE source_generation_id IN (SELECT id FROM generations WHERE created_at=0)");
    assert_eq!(h.engine.run_gc_pass().await.unwrap(),0);
    h.engine.deliver_pending_outbox().await.unwrap();
    assert_eq!(h.engine.run_gc_pass().await.unwrap(),1);
    assert!(matches!(h.engine.retry_exact_inputs(&first.id,None).await,Err(CoreError::PayloadPurged(_))));
}

#[tokio::test]
async fn empty_success_propagates_but_failed_sibling_does_not() {
    let h=Host::new();
    let src=h.node("input_form",json!({}));
    let good=h.node("transform_data",json!({"expression":".n"}));
    let empty=h.node("transform_data",json!({"expression":"empty"}));
    let reject=h.node("publish_files",json!({"min_files":1}));
    let sink=h.node("input_form",json!({}));
    h.edge(&src,&good,"src");
    h.edge(&src,&empty,"src");
    h.edge(&empty,&reject,"filtered");
    h.edge(&reject,&sink,"manifest");
    h.engine.run_box(request(&src,json!({"n":42}))).await.unwrap();
    h.wait(&good,Succeeded,1).await;
    h.wait(&empty,Succeeded,1).await;
    let failure=h.wait(&reject,Failed,1).await;
    assert!(failure.error_detail.unwrap().contains("at least 1"));
    assert_eq!(h.document(&good,"output.json"),42);
    assert_eq!(h.count("SELECT count(*) FROM generations WHERE file_count=0"),1);
    assert_eq!(h.count("SELECT count(*) FROM outbox"),3);
    assert!(h.executions(&sink).is_empty());
}

#[tokio::test]
async fn recovery_detects_same_length_damage_and_cleans_orphans() {
    let h=Host::new();
    let src=h.node("input_form",json!({}));
    h.engine.run_box(request(&src,json!({"n":42}))).await.unwrap();
    h.wait(&src,Succeeded,1).await;
    let gid=h.generation(&src);
    let files=h.engine.db.read(|c|q::list_generation_files(c,&gid)).unwrap();
    let path=h.engine.fs_store.resolve_rel(&files[0].rel_path);
    let len=fs::metadata(&path).unwrap().len();
    fs::remove_file(&path).unwrap();
    fs::write(&path,vec![0;len as usize]).unwrap();
    fs::create_dir_all(h.dir.path().join("staging/aborted")).unwrap();
    fs::create_dir_all(h.dir.path().join("store/p/b/uncommitted")).unwrap();
    let report=recovery::run_startup_recovery(&h.engine).await.unwrap();
    assert_eq!(report.corrupt_generations_marked,1);
    assert_eq!(report.orphan_staging_removed,1);
    assert_eq!(report.orphan_store_removed,1);
    assert_eq!(h.count("SELECT count(*) FROM boxes WHERE current_generation_id IS NOT NULL"),0);
    assert_eq!(h.count("SELECT count(*) FROM generations WHERE lifecycle='corrupt'"),1);
    assert!(h.engine.fs_store.remove_generation_dir("store/../../other").is_err());
}

#[tokio::test]
async fn restart_requeues_safe_attempts_and_flags_uncertain_http() {
    let h=Host::new();
    let get=h.node("fetch_data",json!({"url":"https://example.test","method":"GET"}));
    let post=h.node("fetch_data",json!({"url":"https://example.test","method":"POST"}));
    h.sql("INSERT INTO triggers(id,project_id,box_id,cause,trace_id,state,created_at)
        SELECT id,project_id,id,'manual',id,'accepted',0 FROM boxes;
        INSERT INTO executions(id,project_id,box_id,trigger_id,config_version_id,state,trace_id,queued_at)
        SELECT id,project_id,id,id,current_config_id,'running',id,0 FROM boxes;
        INSERT INTO attempts(id,execution_id,attempt_no,boot_id,fence,lease_expires_at,started_at,state)
        SELECT id,id,1,'old',0,123,0,'running' FROM boxes;");
    let report=recovery::run_startup_recovery(&h.engine).await.unwrap();
    assert_eq!(report.lost_attempts_reconciled,2);
    assert_eq!(h.executions(&get)[0].state,Queued);
    assert_eq!(h.executions(&post)[0].state,Failed);
    assert_eq!(h.executions(&post)[0].error_code.as_deref(),Some("outcome_uncertain"));
    assert_eq!(h.count("SELECT count(*) FROM attempts WHERE state='lost'"),2);
    assert_eq!(recovery::run_startup_recovery(&h.engine).await.unwrap().lost_attempts_reconciled,0);
}
