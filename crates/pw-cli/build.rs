use std::env;

/// A shared build locks features with PITWALL_LOCK (comma-separated ids; see
/// pw_auto::features). A locked feature's CLI subcommand is compiled out entirely — absent from
/// `--help`, not just refused. Each lockable feature gets a `locked_<id>` cfg.
/// Keep in step with pw_auto::features::LOCKABLE.
const LOCKABLE: &[&str] = &["ladder"];

fn main() {
    println!("cargo:rerun-if-env-changed=PITWALL_LOCK");
    for id in LOCKABLE {
        println!("cargo:rustc-check-cfg=cfg(locked_{id})");
    }
    let lock = env::var("PITWALL_LOCK").unwrap_or_default();
    let locked: Vec<String> = lock
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    for id in &locked {
        println!("cargo:rustc-cfg=locked_{id}");
    }
}
