mod common;

use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};
const BIN: &str = env!("CARGO_BIN_EXE_git-disk-detective");
const FIXTURE: &str = include_str!("../proof/direct-targets.json");
const PRIVATE: &str = "private-canary-that-must-not-appear";
static ID: AtomicUsize = AtomicUsize::new(0);
struct Area(PathBuf);
impl Area {
    fn new() -> Self {
        let p = common::test_temp_parent().join(format!(
            "gdd-comparison-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn file(&self, k: &str, b: &[u8]) -> PathBuf {
        let p = self.0.join(k);
        fs::write(&p, b).unwrap();
        p
    }
    fn data(&self, k: &str, v: &Value) -> PathBuf {
        self.file(k, &serde_json::to_vec(v).unwrap())
    }
}
impl Drop for Area {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn run(a: &Path, b: &Path) -> Output {
    run_with(a, b, &[])
}
fn run_with(a: &Path, b: &Path, options: &[&str]) -> Output {
    Command::new(BIN)
        .arg("--compare")
        .arg(a)
        .arg(b)
        .args(options)
        .env("PATH", "")
        .output()
        .unwrap()
}
fn good(o: Output) -> String {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(o.stderr.is_empty());
    String::from_utf8(o.stdout).unwrap()
}
fn rejected(o: Output) {
    assert_eq!(o.status.code(), Some(2));
    assert!(o.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&o.stderr).contains(PRIVATE));
}
fn base() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}

#[test]
fn user_cli_compares_real_reports_after_the_repo_has_moved() {
    let d = Area::new();
    let dest = d.0.join(PRIVATE);
    assert!(Command::new("sh")
        .arg(common::shell_fixture_path(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/build.sh"))))
        .arg(common::shell_fixture_path(&dest))
        .output()
        .unwrap()
        .status
        .success());
    let repo = dest.join("repo");
    let capture = || {
        let o = Command::new(BIN)
            .arg(&repo)
            .args(["--output", "json"])
            .output()
            .unwrap();
        assert!(o.status.success(), "synthetic capture failed: {}", String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    let a = d.file("before.json", &capture());
    fs::write(
        repo.join(".git/objects/pack/tmp_pack_demo"),
        vec![0u8; 1024],
    )
    .unwrap();
    let b = d.file("after.json", &capture());
    fs::rename(&repo, d.0.join("moved")).unwrap();
    let ad = fs::read(&a).unwrap();
    let bd = fs::read(&b).unwrap();
    let out = good(run(&a, &b));
    for label in ["Temporary files:", "Total apparent bytes:"] {
        assert!(out
            .lines()
            .any(|l| l.starts_with(label) && l.ends_with("(delta +1024)")));
    }
    assert!(out.lines().any(|l| l.starts_with("Shared between groups:")
        && !l.contains("unknown")
        && l.ends_with("(delta 0)")));
    assert!(!out.contains(PRIVATE));
    assert!(out.contains("do not identify a writer"));
    assert!(good(run(&b, &a)).contains("(delta -1024)"));
    assert_eq!(ad, fs::read(a).unwrap());
    assert_eq!(bd, fs::read(b).unwrap());
}
#[test]
fn measured_zero_and_unknown_are_distinct_in_both_directions() {
    let d = Area::new();
    let mut x = base();
    x["git"]["reachability_error"] = json!(PRIVATE);
    let u = d.data(PRIVATE, &x);
    x["git"]["reachability_status"] = json!("measured");
    x["git"]["reachability_error"] = Value::Null;
    x["git"]["ref_targets"] = Value::Null;
    x["git"]["reachability"] = json!({"agent_ref_count":0,"other_ref_count":0,"agent_reachable_bytes":0,"other_reachable_bytes":0,"union_reachable_bytes":0,"shared_reachable_bytes":0,"agent_exclusive_bytes":0});
    let m = d.data("measured", &x);
    for (a, b, e) in [
        (&u, &m, "unknown -> 0 (delta unknown)"),
        (&m, &u, "0 -> unknown (delta unknown)"),
        (&u, &u, "unknown -> unknown (delta unknown)"),
        (&m, &m, "0 -> 0 (delta 0)"),
    ] {
        let out = good(run(a, b));
        assert!(out.contains(&format!("Checkpoint-only among enumerated refs: {e}")));
        assert!(!out.contains(PRIVATE));
    }
}
#[test]
fn rejects_bad_version_units_scope_shape_status_files_and_duplicate_fields() {
    let d = Area::new();
    let a = d.file("ok", FIXTURE.as_bytes());
    let base = base();
    for (key, val) in [
        ("/schema_version", json!(2)),
        ("/storage/file_count", json!(-1)),
        ("/storage/file_count", json!(1.1)),
        ("/git/counts/loose_kib", json!("42")),
        ("/measurement/inventory_unit", json!("blocks")),
        ("/measurement/scope", json!(PRIVATE)),
        ("/measurement/scope_includes_descendants", json!(false)),
        ("/measurement/reclaimable_space_estimated", json!(true)),
        ("/git/reachability_status", json!("measured")),
        ("/git/reachability_error", Value::Null),
        ("/git/ref_targets/agent_missing_targets", json!(99)),
    ] {
        let mut x = base.clone();
        *x.pointer_mut(key).unwrap() = val;
        let p = d.data(PRIVATE, &x);
        rejected(run(&a, &p));
        rejected(run(&p, &a));
    }
    let mut x = base.clone();
    x["git"].as_object_mut().unwrap().remove("reachability");
    rejected(run(&a, &d.data(PRIVATE, &x)));
    for raw in [
        format!("{FIXTURE} trailing"),
        FIXTURE.replace(
            "\"schema_version\": 1",
            "\"schema_version\": 2, \"schema_version\": 1",
        ),
        " ".repeat(128 * 1024 + 1),
    ] {
        rejected(run(&a, &d.file(PRIVATE, raw.as_bytes())));
    }
    rejected(run(&a, &d.0));
    rejected(run(&a, &d.0.join("missing")));
    #[cfg(unix)]
    {
        let l = d.0.join("link");
        std::os::unix::fs::symlink(&a, &l).unwrap();
        rejected(run(&a, &l));
    }
}
#[test]
fn exact_wide_deltas_with_unknown_direct_target_check() {
    let d = Area::new();
    let mut z = base();
    for (k, v) in z["storage"].as_object_mut().unwrap() {
        if k.ends_with("_bytes") {
            *v = json!(0);
        }
    }
    z["git"]["ref_targets"] = Value::Null;
    let mut big = z.clone();
    big["storage"]["temporary_bytes"] = json!(u64::MAX);
    big["storage"]["pack_bytes"] = json!(u64::MAX);
    let a = d.data("zero", &z);
    let b = d.data("big", &big);
    let n = i128::from(u64::MAX) * 2;
    assert!(good(run(&a, &b)).contains(&format!("Total apparent bytes: 0 -> {n} (delta +{n})")));
    assert!(good(run(&b, &a)).contains(&format!("Total apparent bytes: {n} -> 0 (delta -{n})")));
}

#[test]
fn checked_in_reports_reproduce_real_example_and_reject_positional_or_inconsistent_data() {
    let root = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/proof/snapshot-comparison"
    ));
    let a = root.join("before.json");
    let b = root.join("after.json");
    assert_eq!(
        good(run(&a, &b)),
        fs::read_to_string(root.join("result.txt")).unwrap()
    );
    let d = Area::new();
    let source: Value = serde_json::from_slice(&fs::read(&b).unwrap()).unwrap();
    for (key, v) in [
        ("/storage", json!([0, 0, 0, 0, 0, 0, 0, 0])),
        ("/git/ref_targets", json!([0, 0, 0, 0])),
        ("/git/reachability/shared_reachable_bytes", json!(u64::MAX)),
    ] {
        let mut x = source.clone();
        *x.pointer_mut(key).unwrap() = v;
        rejected(run(&a, &d.data(PRIVATE, &x)));
    }
    let mut x = source;
    x["git"]["surprise"] = json!(PRIVATE);
    rejected(run(&a, &d.data(PRIVATE, &x)));
}

#[test]
fn direct_target_fields_and_measured_ref_counts_must_match_the_v1_contract() {
    let d = Area::new();
    let a = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/proof/snapshot-comparison/before.json"
    ));
    let base: Value = serde_json::from_slice(&fs::read(a).unwrap()).unwrap();
    for key in ["agent_ref_count", "other_ref_count"] {
        let mut x = base.clone();
        x["git"]["reachability"][key] = json!(999);
        rejected(run(a, &d.data(PRIVATE, &x)));
    }
    let mut x = base;
    x["git"].as_object_mut().unwrap().remove("ref_targets");
    rejected(run(a, &d.data(PRIVATE, &x)));
}
#[cfg(unix)]
#[test]
fn static_nonregular_character_device_is_rejected_without_blocking() {
    use std::os::unix::fs::FileTypeExt;
    let device = Path::new("/dev/null");
    assert!(fs::metadata(device).unwrap().file_type().is_char_device());
    let d = Area::new();
    let output = run(device, &d.file("valid", FIXTURE.as_bytes()));
    assert!(String::from_utf8_lossy(&output.stderr).contains("regular local snapshot file"));
    rejected(output);
}

#[test]
fn opt_in_direct_target_delta_reports_real_missing_checkpoint_without_repair() {
    let d = Area::new();
    let dest = d.0.join(PRIVATE);
    assert!(Command::new("sh")
        .arg(common::shell_fixture_path(Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"), "/fixtures/build.sh"
        ))))
        .arg(common::shell_fixture_path(&dest))
        .output().unwrap().status.success());
    let repo = dest.join("repo");
    let capture = || {
        let o = Command::new(BIN).arg(&repo).args(["--output", "json"]).output().unwrap();
        assert!(o.status.success());
        assert!(o.stderr.is_empty());
        o.stdout
    };
    let before = capture();
    let target = repo.join(".git/refs/codex/turn-diffs/synthetic");
    let missing = "0000000000000000000000000000000000000001";
    fs::write(&target, format!("{missing}\n")).unwrap();
    let after = capture();
    let original = fs::read(&target).unwrap();
    let a = d.file("before.json", &before);
    let b = d.file("after.json", &after);
    let plain = good(run(&a, &b));
    assert!(plain.lines().any(|line| line.starts_with("Total apparent bytes:") && line.ends_with("(delta 0)")));
    assert!(!plain.contains("Direct ref target observations"));
    let opts = ["--include-ref-targets"];
    let out = good(run_with(&a, &b, &opts));
    for row in [
        "Checkpoint refs checked: 1 -> 1 (delta 0)",
        "Checkpoint refs with missing direct targets: 0 -> 1 (delta +1)",
        "Other refs checked: 2 -> 2 (delta 0)",
        "Other refs with missing direct targets: 0 -> 0 (delta 0)",
    ] {
        assert!(out.contains(row), "missing aggregate row: {row}");
    }
    assert!(good(run_with(&b, &a, &opts)).contains(
        "Checkpoint refs with missing direct targets: 1 -> 0 (delta -1)"
    ));
    assert!(!out.contains(PRIVATE) && !out.contains(missing));
    assert_eq!(fs::read(target).unwrap(), original);
    assert_eq!(fs::read(a).unwrap(), before);
    assert_eq!(fs::read(b).unwrap(), after);
}

#[test]
fn opt_in_direct_target_delta_distinguishes_unknown_zero_and_large_values() {
    let d = Area::new();
    let mut unknown = base();
    unknown["git"]["ref_targets"] = Value::Null;
    let u = d.data("unknown", &unknown);
    let mut zero = unknown.clone();
    zero["git"]["ref_targets"] = json!({"agent_refs_checked":0,"agent_missing_targets":0,"other_refs_checked":0,"other_missing_targets":0});
    let z = d.data("zero", &zero);
    let mut big = zero;
    big["git"]["ref_targets"]["agent_refs_checked"] = json!(u64::MAX);
    big["git"]["ref_targets"]["agent_missing_targets"] = json!(u64::MAX);
    let b = d.data("big", &big);
    let opts = ["--include-ref-targets"];
    for (a, b, row) in [
        (&u, &z, "unknown -> 0 (delta unknown)"),
        (&z, &u, "0 -> unknown (delta unknown)"),
        (&u, &u, "unknown -> unknown (delta unknown)"),
        (&z, &z, "0 -> 0 (delta 0)"),
    ] {
        let out = good(run_with(a, b, &opts));
        for label in [
            "Checkpoint refs checked",
            "Checkpoint refs with missing direct targets",
            "Other refs checked",
            "Other refs with missing direct targets",
        ] {
            assert!(out.contains(&format!("{label}: {row}")));
        }
    }
    assert!(good(run_with(&z, &b, &opts)).contains(&format!("Checkpoint refs with missing direct targets: 0 -> {} (delta +{})", u64::MAX, u64::MAX)));
    assert!(good(run_with(&b, &z, &opts)).contains(&format!("Checkpoint refs with missing direct targets: {} -> 0 (delta -{})", u64::MAX, u64::MAX)));
    rejected(run_with(&z, &b, &["--include-ref-targets", "--include-ref-targets"]));
    rejected(run_with(&z, &b, &[PRIVATE]));
    big["git"]["ref_targets"]["agent_refs_checked"] = json!(0);
    rejected(run_with(&z, &d.data("invalid", &big), &opts));
}
