use std::process::Command;

fn run(args: &[&str], keys: Option<&str>, primary: Option<&str>) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_conbira-cli"));
    command
        .args(args)
        .env_remove("CONBIRA_KMS__KEYS")
        .env_remove("CONBIRA_KMS__PRIMARY_KEK_ID");
    if let Some(keys) = keys {
        command.env("CONBIRA_KMS__KEYS", keys);
    }
    if let Some(primary) = primary {
        command.env("CONBIRA_KMS__PRIMARY_KEK_ID", primary);
    }
    command.output().unwrap()
}

#[test]
fn generate_creates_valid_initial_keyring() {
    let output = run(&["kek", "generate", "--id", "test-kek-2026-01"], None, None);
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    let keys = output
        .lines()
        .next()
        .unwrap()
        .strip_prefix("CONBIRA_KMS__KEYS=")
        .unwrap();
    assert!(espr::kms::Keyring::new(keys, "test-kek-2026-01").is_ok());
    assert!(
        output
            .lines()
            .any(|line| line == "CONBIRA_KMS__PRIMARY_KEK_ID=test-kek-2026-01")
    );
}

#[test]
fn add_preserves_existing_key_and_primary() {
    let existing = "test-kek-2026-01:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
    let output = run(
        &["kek", "add", "--id", "test-kek-2026-02"],
        Some(existing),
        Some("test-kek-2026-01"),
    );
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    let keys = output
        .lines()
        .next()
        .unwrap()
        .strip_prefix("CONBIRA_KMS__KEYS=")
        .unwrap();
    let keyring = espr::kms::Keyring::new(keys, "test-kek-2026-01").unwrap();
    assert_eq!(keyring.get("test-kek-2026-01").unwrap(), &[1; 32]);
    assert_eq!(keyring.get("test-kek-2026-02").unwrap().len(), 32);
    assert!(
        output
            .lines()
            .any(|line| line == "CONBIRA_KMS__PRIMARY_KEK_ID=test-kek-2026-01")
    );
}

#[test]
fn add_rejects_duplicate_id() {
    let existing = "test-kek-2026-01:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
    let output = run(
        &["kek", "add", "--id", "test-kek-2026-01"],
        Some(existing),
        Some("test-kek-2026-01"),
    );
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}
