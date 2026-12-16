fn main() {
    let dist = std::path::Path::new("../../web/dist");
    println!("cargo:rerun-if-changed=../../web/dist");
    if std::env::var("PROFILE").as_deref() == Ok("release") && !dist.join("index.html").is_file() {
        panic!("Build the operator UI first: npm --prefix web ci && npm --prefix web run build");
    }
    // RustEmbed needs an existing directory even for backend-only debug tests.
    std::fs::create_dir_all(dist).expect("create web/dist");
}
