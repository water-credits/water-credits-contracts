//! Build script for the integration-test crate.
//!
//! Builds the `credit_token` release WASM via `stellar contract build` into a
//! private target directory under `OUT_DIR` so integration tests can deploy
//! real SEP-41 contract bytecode via `project_registry`.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../contracts/credit_token/src");
    println!("cargo:rerun-if-changed=../contracts/credit_token/Cargo.toml");
    println!("cargo:rerun-if-changed=../contracts/shared/src");
    println!("cargo:rerun-if-changed=../contracts/shared/Cargo.toml");

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let wasm_target_dir = out_dir.join("wasm-target");
    let wasm_out_dir = out_dir.join("wasms");
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let workspace_root = manifest_dir.parent().unwrap().to_path_buf();

    let status = Command::new("stellar")
        .current_dir(&workspace_root)
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env("CARGO_TARGET_DIR", &wasm_target_dir)
        .args([
            "contract",
            "build",
            "--package",
            "credit_token",
            "--out-dir",
            wasm_out_dir.to_str().unwrap(),
        ])
        .status()
        .expect("failed to run `stellar contract build`");

    if !status.success() {
        panic!("`stellar contract build --package credit_token` failed");
    }

    let wasm_path = wasm_out_dir.join("credit_token.wasm");
    assert!(
        wasm_path.exists(),
        "expected wasm artifact at {}",
        wasm_path.display()
    );
    println!("cargo:rustc-env=CREDIT_TOKEN_WASM={}", wasm_path.display());
}
