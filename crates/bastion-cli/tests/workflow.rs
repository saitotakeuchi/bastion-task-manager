use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::TempDir;

fn bastion() -> Command {
    Command::cargo_bin("bastion-cli").unwrap()
}

/// Full end-to-end workflow:
/// init → agent register → task create → task list → task claim →
/// task update --status → task stats → audit log
#[test]
fn full_workflow() {
    let tmp = TempDir::new().unwrap();
    let config_path = tmp.path().join("bastion.toml");
    let db_path = tmp.path().join("bastion.db");
    let config_str = config_path.to_str().unwrap();
    let db_str = db_path.to_str().unwrap();

    // 1. init
    bastion()
        .args(["init", "--config-path", config_str, "--db-path", db_str])
        .assert()
        .success()
        .stdout(predicate::str::contains("Created config"))
        .stdout(predicate::str::contains("Registration token:"))
        .stdout(predicate::str::contains("Initialized database"));

    // 2. init again warns
    bastion()
        .args(["init", "--config-path", config_str, "--db-path", db_str])
        .assert()
        .success()
        .stderr(predicate::str::contains("already exists"));

    // 3. agent register
    let agent_output = bastion()
        .args([
            "--config", config_str,
            "agent", "register",
            "--name", "workflow-agent",
            "--specializations", "backend",
        ])
        .output()
        .unwrap();
    assert!(agent_output.status.success());
    let agent_stdout = String::from_utf8_lossy(&agent_output.stdout);
    assert!(agent_stdout.contains("Registered agent:"));
    assert!(agent_stdout.contains("API Key: bst_"));
    assert!(agent_stdout.contains("WARNING:"));

    // Extract agent ID
    let agent_id = agent_stdout
        .lines()
        .find(|l| l.starts_with("Registered agent:"))
        .unwrap()
        .split(": ")
        .nth(1)
        .unwrap()
        .trim();

    // 4. task create
    let create_output = bastion()
        .args([
            "--config", config_str,
            "--format", "json",
            "task", "create",
            "--title", "E2E test task",
            "--status", "queued",
            "--spec", "backend",
            "--priority", "5",
        ])
        .output()
        .unwrap();
    assert!(create_output.status.success());
    let create_json: serde_json::Value =
        serde_json::from_slice(&create_output.stdout).unwrap();
    let task_id = create_json["id"].as_str().unwrap().to_string();
    assert_eq!(create_json["status"], "queued");
    assert_eq!(create_json["title"], "E2E test task");

    // 5. task list (JSON)
    let list_output = bastion()
        .args([
            "--config", config_str,
            "--format", "json",
            "task", "list",
            "--status", "queued",
        ])
        .output()
        .unwrap();
    assert!(list_output.status.success());
    let list_json: Vec<serde_json::Value> =
        serde_json::from_slice(&list_output.stdout).unwrap();
    assert_eq!(list_json.len(), 1);
    assert_eq!(list_json[0]["title"], "E2E test task");

    // 6. task get
    bastion()
        .args([
            "--config", config_str,
            "--format", "json",
            "task", "get", &task_id,
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("E2E test task"));

    // 7. task claim
    bastion()
        .args([
            "--config", config_str,
            "--format", "json",
            "task", "claim", &task_id,
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("in_progress"));

    // 8. task update (advance through transitions to done)
    // in_progress -> needs_review
    bastion()
        .args([
            "--config", config_str,
            "--format", "json",
            "task", "update", &task_id,
            "--status", "needs_review",
        ])
        .assert()
        .success();

    // needs_review -> validating
    bastion()
        .args([
            "--config", config_str,
            "--format", "json",
            "task", "update", &task_id,
            "--status", "validating",
        ])
        .assert()
        .success();

    // validating -> done
    bastion()
        .args([
            "--config", config_str,
            "--format", "json",
            "task", "update", &task_id,
            "--status", "done",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"status\": \"done\""));

    // 9. task stats
    let stats_output = bastion()
        .args([
            "--config", config_str,
            "--format", "json",
            "task", "stats",
        ])
        .output()
        .unwrap();
    assert!(stats_output.status.success());
    let stats_json: serde_json::Value =
        serde_json::from_slice(&stats_output.stdout).unwrap();
    assert_eq!(stats_json["total"], 1);
    assert_eq!(stats_json["by_status"]["done"], 1);

    // 10. audit log
    let audit_output = bastion()
        .args([
            "--config", config_str,
            "--format", "json",
            "audit", "log",
        ])
        .output()
        .unwrap();
    assert!(audit_output.status.success());
    let audit_json: Vec<serde_json::Value> =
        serde_json::from_slice(&audit_output.stdout).unwrap();
    // We should have entries for: agent_created, task_created, task_claimed, task_updated (x3)
    assert!(audit_json.len() >= 5, "Expected at least 5 audit entries, got {}", audit_json.len());
    let actions: Vec<&str> = audit_json
        .iter()
        .filter_map(|e| e["action"].as_str())
        .collect();
    assert!(actions.contains(&"task_created"));
    assert!(actions.contains(&"task_claimed"));
    assert!(actions.contains(&"task_updated"));

    // 11. status list
    bastion()
        .args([
            "--config", config_str,
            "--format", "json",
            "status", "list",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("queued"));

    // tmp dir and database are automatically cleaned up
}
