// The single owner controls launch-scoped credentials. Never expose these to Fetch or templates.
use parking_lot::RwLock;
static SESSION: RwLock<(&'static str, Option<String>)> = RwLock::new(("unset", None));
pub fn set(mode: &'static str, key: Option<String>) {
    *SESSION.write() = (mode, key)
}
pub fn mode() -> &'static str {
    SESSION.read().0
}
pub fn temporary_key() -> Option<String> {
    SESSION.read().1.clone()
}
pub fn default_model() -> &'static str {
    match mode() {
        "openrouter" => "ember",
        "local" => "local",
        _ => "offline",
    }
}
