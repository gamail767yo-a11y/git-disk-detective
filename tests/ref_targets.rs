mod common;

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);
impl Fixture {
    fn new(commit: bool) -> Self {
        let root = common::test_temp_parent().join(format!(
            "gdd-ref-targets-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "--template=", "-q", "-b", "synthetic"]);
        if commit {
            git(
                &root,
                &[
                    "-c",
                    "user.name=Synthetic",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "--allow-empty",
                    "-qm",
                    "Synthetic",
                ],
            );
        }
        Self(root)
    }
    fn target(&self, rel: &str, value: &str) {
        let target = self.0.join(".git/refs").join(rel);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, format!("{value}\n")).unwrap();
    }
    fn report(&self, format: &str) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_git-disk-detective"))
            .arg(&self.0)
            .args(["--output", format])
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        assert!(output.stderr.is_empty());
        String::from_utf8(output.stdout).unwrap()
    }
    fn json(&self) -> Value {
        serde_json::from_str(&self.report("json")).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn git(root: &Path, args: &[&str]) -> String {
    let got = Command::new("git")
        .args(["-C"])
        .arg(root)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_CONFIG_COUNT", "0")
        .output()
        .unwrap();
    assert!(got.status.success(), "{:?}", got.stderr);
    String::from_utf8(got.stdout).unwrap().trim().to_string()
}
const MISSING: &str = "0000000000000000000000000000000000000001";

#[test]
fn missing_checkpoint_is_counted_even_when_all_reachability_bytes_are_unavailable() {
    let repo = Fixture::new(true);
    repo.target("codex/turn-diffs/checkpoints/synthetic-secret", MISSING);
    let report = repo.json();
    let observed = &report["git"]["ref_targets"];
    assert_eq!(observed["agent_refs_checked"], 1);
    assert_eq!(observed["agent_missing_targets"], 1);
    assert_eq!(observed["other_refs_checked"], 1);
    assert_eq!(observed["other_missing_targets"], 0);
    assert!(report["git"]["reachability"].is_null());
    assert!(report["storage"]["file_count"].as_u64().unwrap() > 0);
}
#[test]
fn same_missing_oid_counts_multiple_refs_and_preserves_scope_split() {
    let repo = Fixture::new(true);
    repo.target("codex/turn-diffs/checkpoints/first", MISSING);
    repo.target("codex/turn-diffs/checkpoints/second", MISSING);
    repo.target("heads/ghost", MISSING);
    let got = repo.json();
    let counts = &got["git"]["ref_targets"];
    assert_eq!(counts["agent_missing_targets"], 2);
    assert_eq!(counts["other_missing_targets"], 1);
    assert_eq!(counts["other_refs_checked"], 2);
}
#[test]
fn healthy_shared_target_does_not_trigger_false_missing_evidence() {
    let repo = Fixture::new(true);
    let head = git(&repo.0, &["rev-parse", "HEAD"]);
    repo.target("codex/turn-diffs/checkpoints/synthetic", &head);
    let got = repo.json();
    assert_eq!(got["git"]["ref_targets"]["agent_missing_targets"], 0);
    assert_eq!(got["git"]["ref_targets"]["other_missing_targets"], 0);
    assert_eq!(got["git"]["reachability_status"], "measured");
}
#[test]
fn empty_repository_is_observed_zeros_not_unknown() {
    let repo = Fixture::new(false);
    let got = repo.json();
    let direct = &got["git"]["ref_targets"];
    for field in [
        "agent_refs_checked",
        "other_refs_checked",
        "agent_missing_targets",
        "other_missing_targets",
    ] {
        assert_eq!(direct[field], 0);
    }
    assert_eq!(got["git"]["reachability_status"], "measured");
}
#[test]
fn exact_scope_does_not_include_visually_similar_name() {
    let repo = Fixture::new(true);
    repo.target("codex/turn-diffs-other/checkpoints/ghost", MISSING);
    let got = repo.json();
    assert_eq!(got["git"]["ref_targets"]["agent_missing_targets"], 0);
    assert_eq!(got["git"]["ref_targets"]["other_missing_targets"], 1);
}
#[test]
fn human_and_json_reports_redact_paths_ref_names_and_ids_without_mutation() {
    let repo = Fixture::new(true);
    let rel = "codex/turn-diffs/checkpoints/synthetic-private-marker";
    repo.target(rel, MISSING);
    let r = repo.0.join(".git/refs").join(rel);
    let initial = fs::read(&r).unwrap();
    let timestamp = fs::metadata(&r).unwrap().modified().unwrap();
    for format in ["json", "text", "html"] {
        let report = repo.report(format);
        assert!(!report.contains("synthetic-private-marker"));
        assert!(!report.contains(MISSING));
        assert!(!report.contains(repo.0.to_str().unwrap()));
        assert!(
            report.to_lowercase().contains("missing direct targets")
                || report.contains("agent_missing_targets")
        );
    }
    assert_eq!(fs::read(&r).unwrap(), initial);
    assert_eq!(fs::metadata(&r).unwrap().modified().unwrap(), timestamp);
}

#[test]
fn packed_missing_checkpoint_is_counted_redacted_and_not_repaired() {
    let repo = Fixture::new(true);
    let head = git(&repo.0, &["rev-parse", "HEAD"]);
    assert_ne!(head, MISSING);
    git(&repo.0, &["pack-refs", "--all", "--prune"]);

    let packed = repo.0.join(".git/packed-refs");
    let ordinary = repo.0.join(".git/refs/heads/synthetic");
    let checkpoint_ref = "refs/codex/turn-diffs/checkpoints/packed-private-marker";
    let checkpoint = repo.0.join(".git").join(checkpoint_ref);
    assert!(!ordinary.exists(), "ordinary ref must also be packed");
    assert!(!checkpoint.exists(), "checkpoint must not exist as a loose ref");

    // Two sorted, syntactically valid packed refs. Only the ordinary target
    // exists in this disposable repository; writing the absent checkpoint
    // directly lets us exercise observation without invoking Git repair.
    let fixture = format!(
        "# pack-refs with: sorted\n{MISSING} {checkpoint_ref}\n{head} refs/heads/synthetic\n"
    );
    fs::write(&packed, fixture.as_bytes()).unwrap();
    let direct = git(
        &repo.0,
        &["for-each-ref", "--format=%(objectname) %(refname)"],
    );
    let expected_missing = format!("{MISSING} {checkpoint_ref}");
    let expected_present = format!("{head} refs/heads/synthetic");
    assert!(direct.lines().any(|line| line == expected_missing));
    assert!(direct.lines().any(|line| line == expected_present));

    let head_file = repo.0.join(".git/HEAD");
    let packed_bytes = fs::read(&packed).unwrap();
    let packed_time = fs::metadata(&packed).unwrap().modified().unwrap();
    let head_bytes = fs::read(&head_file).unwrap();
    let head_time = fs::metadata(&head_file).unwrap().modified().unwrap();

    let report = repo.json();
    let observed = &report["git"]["ref_targets"];
    assert_eq!(observed["agent_refs_checked"], 1);
    assert_eq!(observed["agent_missing_targets"], 1);
    assert_eq!(observed["other_refs_checked"], 1);
    assert_eq!(observed["other_missing_targets"], 0);
    assert_eq!(report["git"]["reachability_status"], "unavailable");
    assert!(report["git"]["reachability"].is_null());
    assert!(report["storage"]["file_count"].as_u64().unwrap() > 0);
    assert_eq!(report["measurement"]["cleanup_performed"], false);

    for format in ["json", "text", "html"] {
        let rendered = repo.report(format);
        assert!(!rendered.contains("packed-private-marker"));
        assert!(!rendered.contains(MISSING));
        assert!(!rendered.contains(head.as_str()));
        assert!(!rendered.contains(repo.0.to_str().unwrap()));
        assert!(
            rendered.to_lowercase().contains("missing direct targets")
                || rendered.contains("agent_missing_targets")
        );
    }
    assert_eq!(fs::read(&packed).unwrap(), packed_bytes);
    assert_eq!(fs::metadata(&packed).unwrap().modified().unwrap(), packed_time);
    assert_eq!(fs::read(&head_file).unwrap(), head_bytes);
    assert_eq!(fs::metadata(&head_file).unwrap().modified().unwrap(), head_time);
    assert!(!ordinary.exists());
    assert!(!checkpoint.exists());
}
