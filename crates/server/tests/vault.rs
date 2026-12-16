use auto_core::{db::queries, vault::Vault};
use std::process::Command;

#[test]
fn offline_rotation_changes_key_for_existing_and_future_secrets() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_auto"))
            .current_dir(dir.path())
            .env_clear()
            .args(["--data-dir", "."])
            .args(args)
            .output()
            .unwrap()
    };
    assert!(run(&["secret", "set", "test", "private"]).status.success());
    std::fs::write(dir.path().join("next.key"), "cd".repeat(32))?;
    let rotate = run(&["secret", "rotate-key", "--new-key-file", "next.key"]);
    assert!(
        rotate.status.success(),
        "{}",
        String::from_utf8_lossy(&rotate.stderr)
    );
    assert!(!run(&["secret", "set", "bad", "value"]).status.success());
    assert!(run(&[
        "--master-key-file",
        "next.key",
        "secret",
        "set",
        "second",
        "value"
    ])
    .status
    .success());
    let conn = rusqlite::Connection::open(dir.path().join("auto.sqlite3"))?;
    let key = Vault::from_raw_key([0xcd; 32], 1).verified(&conn)?;
    assert_eq!(key.key_version(), 2);
    assert_eq!(queries::list_secrets(&conn, None)?.len(), 2);
    for (name, expected) in [("test", "private"), ("second", "value")] {
        let (cipher, nonce, version): (Vec<u8>, Vec<u8>, i64) = conn.query_row(
            "SELECT ciphertext,nonce,key_version FROM secrets WHERE name=?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!(key.decrypt_string(&cipher, &nonce)?, expected);
        assert_eq!(version, 2);
    }
    Ok(())
}
