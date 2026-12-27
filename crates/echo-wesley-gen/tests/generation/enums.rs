// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Compile the generated module unchanged, including a checkpoint input
//! that delegates to the enum codec under both sets of derives.

use super::{shared_consumer_target_dir, wesley_gen_binary, write_basic_generated_crate};
use std::{fs::OpenOptions, io::Write, process::Command};

const SCHEMA: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/checkpoint.graphql"
);

fn check_consumer(label: &str, args: &[&str]) {
    let output = Command::new(wesley_gen_binary())
        .args(["--schema", SCHEMA])
        .args(args)
        .output()
        .expect("run the generator");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = String::from_utf8(output.stdout).expect("Rust source");
    let dir = write_basic_generated_crate(&generated, label, args.contains(&"--no-std"));
    let minicbor = args.contains(&"--minicbor");
    let mut manifest = OpenOptions::new()
        .append(true)
        .open(dir.join("Cargo.toml"))
        .unwrap();
    if minicbor {
        writeln!(manifest, r#"minicbor = {{ version = "0.25", default-features = false, features = ["derive", "alloc"] }}"#).unwrap();
    }
    writeln!(manifest, "[features]\ncbor = []").unwrap();
    let mut lib = OpenOptions::new()
        .append(true)
        .open(dir.join("src/lib.rs"))
        .unwrap();
    lib.write_all(include_bytes!("../fixtures/checkpoint_consumer.rs"))
        .unwrap();
    let result = Command::new("cargo")
        .env("CARGO_TARGET_DIR", shared_consumer_target_dir())
        .current_dir(dir)
        .args(["test", "--lib"])
        .args(minicbor.then_some("--features=cbor"))
        .output()
        .expect("run consumer");
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        result.status.success() && stdout.contains("1 passed"),
        "{label}\n{stdout}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    if !minicbor {
        assert!(!generated.contains("minicbor"));
        assert!(!generated.contains("#[cbor("));
        assert!(!generated.contains("#[n("));
    }
}

#[test]
fn default_enum() {
    check_consumer("enum-default", &[]);
}

#[test]
fn contract_host_enum() {
    check_consumer("enum-host", &["--contract-host"]);
}

#[test]
fn no_std_enum() {
    check_consumer("enum-no-std", &["--no-std"]);
}

#[test]
fn minicbor_enum() {
    check_consumer("enum-cbor", &["--minicbor"]);
}

#[test]
fn contract_host_minicbor_enum() {
    check_consumer("enum-host-cbor", &["--contract-host", "--minicbor"]);
}

#[test]
fn no_std_minicbor_enum() {
    check_consumer("enum-no-std-cbor", &["--no-std", "--minicbor"]);
}
