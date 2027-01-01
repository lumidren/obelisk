//! Shared small utilities. Standard library only.
//!
//! Nothing in here knows anything about hardware, RISC-V or control.
//! It exists so that every crate can have deterministic random numbers and
//! machine-readable result files without an external dependency.

pub mod json;
pub mod rng;

pub use json::Json;
pub use rng::Rng;

/// True when `scripts/check.sh --fast` asked for short test sizes.
pub fn fast_mode() -> bool {
    std::env::var("OBELISK_FAST").map(|v| v == "1").unwrap_or(false)
}

/// Pick a test size: `full` normally, `fast` under `--fast`.
pub fn sized(full: u64, fast: u64) -> u64 {
    if fast_mode() {
        fast
    } else {
        full
    }
}

/// Walk up from the current directory to the workspace root (the folder that
/// holds `docs/architecture.md`). Test runners use it to find `results/`.
pub fn repo_root() -> std::path::PathBuf {
    let mut p = std::env::current_dir().expect("current dir");
    loop {
        if p.join("docs").join("architecture.md").exists() {
            return p;
        }
        if !p.pop() {
            panic!("not inside the obelisk repository");
        }
    }
}

/// Merge `pairs` into `results/<name>.json`, keeping keys written by other
/// runners of the same file. Keys are kept sorted so diffs stay small.
pub fn write_results(name: &str, pairs: &[(&str, Json)]) {
    // Tests of one binary run side by side and may merge into the same file.
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = repo_root().join("results");
    std::fs::create_dir_all(&dir).expect("create results dir");
    let path = dir.join(format!("{name}.json"));
    let mut obj: Vec<(String, Json)> = match std::fs::read_to_string(&path) {
        Ok(text) => match Json::parse(&text) {
            Ok(Json::Obj(o)) => o,
            _ => Vec::new(),
        },
        Err(_) => Vec::new(),
    };
    for (k, v) in pairs {
        if let Some(slot) = obj.iter_mut().find(|(ek, _)| ek == k) {
            slot.1 = v.clone();
        } else {
            obj.push((k.to_string(), v.clone()));
        }
    }
    obj.sort_by(|a, b| a.0.cmp(&b.0));
    let mut text = Json::Obj(obj).pretty();
    text.push('\n');
    std::fs::write(&path, text).expect("write results file");
}
