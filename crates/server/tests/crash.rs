#![cfg(all(unix, debug_assertions, feature = "crash-tests"))]

use rusqlite::{Connection, OpenFlags};
use std::{
    os::unix::process::ExitStatusExt,
    path::Path,
    process::{Child, Command},
    time::{Duration, Instant},
};

struct Host(Child);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn start(root: &Path, point: Option<&str>) -> Host {
    let addr = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_auto"));
    cmd.env_clear().arg("--data-dir").arg(root).args([
        "serve",
        "--no-auth-local",
        "--seed-starter=true",
        "--listen",
        &addr.to_string(),
    ]);
    if let Some(point) = point {
        cmd.env("AUTO_TEST_CRASH_POINT", point);
    }
    let mut host = Host(cmd.spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    loop {
        assert!(host.0.try_wait().unwrap().is_none());
        assert!(Instant::now() < deadline, "startup failed: {point:?}");
        if client
            .get(format!("http://{addr}/api/health/ready"))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            if point.is_some() {
                let graph: serde_json::Value = client
                    .get(format!("http://{addr}/api/projects"))
                    .send()
                    .await
                    .unwrap()
                    .json()
                    .await
                    .unwrap();
                let id = graph["projects"][0]["id"].as_str().unwrap();
                let graph: serde_json::Value = client
                    .get(format!("http://{addr}/api/projects/{id}/graph"))
                    .send()
                    .await
                    .unwrap()
                    .json()
                    .await
                    .unwrap();
                for b in graph["boxes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|b| b["enabled"] == false && b["app_id"] == "publish_files")
                {
                    client.post(format!("http://{addr}/api/v2/projects/{id}/activations")).json(&serde_json::json!({"box_id":b["id"],"revision":b["config_rev"],"enabled":true})).send().await.unwrap().error_for_status().unwrap();
                }
                let src = graph["boxes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|b| b["app_id"] == "asset_table")
                    .unwrap()["id"]
                    .as_str()
                    .unwrap();
                // The client may lose its response if the process dies immediately.
                let _ = client
                    .post(format!("http://{addr}/api/boxes/{src}/runs"))
                    .json(&serde_json::json!({}))
                    .send()
                    .await;
            }
            return host;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn count(db: &Connection, sql: &str) -> usize {
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[tokio::test]
async fn sigkill_at_every_generation_boundary() {
    for point in [
        "staged",
        "manifest_synced",
        "renamed",
        "committed",
        "delivered",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut victim = start(root, Some(point)).await;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = victim.0.try_wait().unwrap() {
                assert_eq!(status.signal(), Some(libc::SIGKILL), "{point}");
                break;
            }
            assert!(Instant::now() < deadline, "did not reach {point}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let open = || {
            Connection::open_with_flags(root.join("auto.sqlite3"), OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap()
        };
        let committed = matches!(point, "committed" | "delivered");
        {
            let db = open();
            assert_eq!(
                count(&db, "SELECT count(*) FROM generations"),
                usize::from(committed),
                "{point}"
            );
            assert_eq!(
                count(&db, "SELECT count(*) FROM executions WHERE state='queued'"),
                usize::from(point == "delivered"),
                "{point}"
            );
        }
        let _restarted = start(root, None).await;
        let db = open();
        let deadline = Instant::now() + Duration::from_secs(10);
        // The saved source manifest is replayable. A crash before adoption
        // retries within the original execution and must produce one delivery per edge.
        let expected = 4usize;
        while count(
            &db,
            "SELECT count(*) FROM executions WHERE state='succeeded'",
        ) < expected
        {
            assert!(
                Instant::now() < deadline,
                "downstream execution stalled after {point}"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(
            count(&db, "SELECT count(*) FROM executions"),
            expected,
            "{point}"
        );
        assert_eq!(
            count(&db, "SELECT count(*) FROM attempts WHERE state='lost'"),
            usize::from(!committed)
        );
        assert_eq!(
            count(&db, "SELECT count(*) FROM executions WHERE state='failed'"),
            0
        );
        assert_eq!(
            count(&db, "SELECT count(*) FROM attempts"),
            expected + usize::from(!committed)
        );
        assert_eq!(
            count(&db, "SELECT count(distinct execution_id) FROM generations"),
            expected
        );
        assert_eq!(
            count(&db, "SELECT count(*) FROM outbox WHERE state='delivered'"),
            3
        );
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM generations WHERE lifecycle='committed'"
            ),
            expected
        );
        assert_eq!(root.join("staging").read_dir().unwrap().count(), 0);
        let mut dirs = 0;
        for project in root.join("store").read_dir().unwrap() {
            for node in project.unwrap().path().read_dir().unwrap() {
                dirs += node.unwrap().path().read_dir().unwrap().count();
            }
        }
        assert_eq!(dirs, expected, "orphan generation after {point}");
        let mut stmt = db.prepare("SELECT rel_path,sha256 FROM files UNION ALL SELECT rel_path || '/manifest.json',manifest_sha256 FROM generations").unwrap();
        for file in stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .unwrap()
        {
            let (path, digest) = file.unwrap();
            assert_eq!(
                auto_core::fs_store::compute_file_sha256(&root.join(path)).unwrap(),
                digest
            );
        }
    }
}
