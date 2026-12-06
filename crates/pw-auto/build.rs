fn main() {
    // A build flavour is chosen by PITWALL_LOCK (see src/features.rs). Rebuild when it changes so
    // the baked-in lock list stays current.
    println!("cargo:rerun-if-env-changed=PITWALL_LOCK");
}
