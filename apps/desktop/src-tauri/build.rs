fn main() {
    // Rebuild when the build flavour changes (PITWALL_LOCK; see pw_auto::features).
    println!("cargo:rerun-if-env-changed=PITWALL_LOCK");
    println!("cargo:rerun-if-env-changed=PITWALL_CHINA_LAB_OWNER");
    // Rebuild when the licence public key changes (PITWALL_LICENSE_PUBKEY; see src/license.rs), so
    // turning licensing on or off actually recompiles instead of reusing a stale object.
    println!("cargo:rerun-if-env-changed=PITWALL_LICENSE_PUBKEY");
    tauri_build::build();
}
