use super::*;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const COUNTS: &[u8] = b"count: 4\nsize: 16\nin-pack: 7\npacks: 2\nsize-pack: 9\nprune-packable: 3\ngarbage: 1\nsize-garbage: 8\n";

#[test]
fn counts_keep_disk_kib_and_counters_separate() {
    assert_eq!(
        count_rows(COUNTS).unwrap(),
        GitCounts {
            loose_count: 4,
            loose_kib: 16,
            in_pack: 7,
            packs: 2,
            pack_kib: 9,
            prune_packable: 3,
            garbage_count: 1,
            garbage_kib: 8,
        }
    );
}

#[test]
fn counts_do_not_default_missing_pack_kib_to_zero() {
    assert!(count_rows(b"count: 1\nsize: 2\n").is_err());
}

#[test]
fn conflicting_duplicate_count_is_not_a_complete_measurement() {
    let mut counts = COUNTS.to_vec();
    counts.extend_from_slice(b"count: 9\n");
    assert!(count_rows(&counts).is_err());
}

#[test]
fn alternate_from_git_output_is_rejected_without_path() {
    let mut counts = COUNTS.to_vec();
    counts.extend_from_slice(b"alternate: /private/object/store\n");
    let error = count_rows(&counts).unwrap_err();
    assert!(error.contains("Alternate"));
    assert!(!error.contains("/private"));
}

#[test]
fn unknown_future_fields_do_not_overwrite_known_fields() {
    let mut counts = COUNTS.to_vec();
    counts.extend_from_slice(b"future-counter: 81\n");
    assert_eq!(count_rows(&counts), count_rows(COUNTS));
}

#[test]
fn decimals_reject_negative_whitespace_overflow_and_exponents() {
    for invalid in [
        b"-2".as_slice(),
        b"+2",
        b" 2",
        b"2 ",
        b"2E2",
        b"18446744073709551616",
        b"",
    ] {
        assert_eq!(number(invalid), None);
    }
    assert_eq!(number(b"18446744073709551615"), Some(u64::MAX));
}

#[test]
fn config_detection_covers_unconditional_and_conditional_includes() {
    assert!(config_mentions_includes(b"core.bare\0include.path\0"));
    assert!(config_mentions_includes(
        b"IncludeIf.gitdir:some/path/.PaTh\0"
    ));
    assert!(!config_mentions_includes(
        b"remote.origin.url\0core.bare\0custom.include.path\0"
    ));
}

fn refrow(length: usize, digit: u8, name: &[u8]) -> Vec<u8> {
    let mut row = vec![digit; length];
    row.push(0);
    row.extend_from_slice(name);
    row.push(b'\n');
    row
}

#[test]
fn unborn_repo_can_have_a_complete_empty_ref_list() {
    let roots = ref_rows(b"").unwrap();
    assert!(roots.agent.is_empty() && roots.other.is_empty());
}

#[test]
fn exact_name_and_descendants_are_agent_but_prefix_lookalikes_are_not() {
    assert!(is_agent_ref(b"refs/codex/turn-diffs"));
    assert!(is_agent_ref(b"refs/codex/turn-diffs/session"));
    assert!(!is_agent_ref(b"refs/codex/turn-diffs-backup"));
    assert!(!is_agent_ref(b"refs/heads/codex/turn-diffs"));
    assert!(!is_agent_ref(b"refs/codex/turn-diffs/"));
}

#[test]
fn shared_oid_deduplicates_roots_but_still_counts_ref_names() {
    let mut raw = refrow(40, b'a', b"refs/codex/turn-diffs/new");
    raw.extend(refrow(40, b'a', b"refs/codex/turn-diffs/old"));
    raw.extend(refrow(40, b'a', b"refs/tags/keep"));
    let r = ref_rows(&raw).unwrap();
    assert_eq!((r.agent_count, r.other_count), (2, 1));
    assert_eq!((r.agent.len(), r.other.len()), (1, 1));
}

#[test]
fn anonymous_ref_scoping_does_not_depend_on_utf8_filenames() {
    let r = ref_rows(&refrow(40, b'a', b"refs/remotes/origin/non-\xff")).unwrap();
    assert_eq!((r.agent_count, r.other_count), (0, 1));
}

#[test]
fn sha256_object_names_supported_without_incomplete_abbreviations() {
    assert_eq!(
        ref_rows(&refrow(64, b'e', b"refs/heads/main"))
            .unwrap()
            .other_count,
        1
    );
    assert!(ref_rows(&refrow(63, b'e', b"refs/heads/main")).is_err());
}

#[test]
fn a_mixed_ref_object_id_width_is_not_a_single_snapshot() {
    let mut raw = refrow(40, b'a', b"refs/heads/main");
    raw.extend(refrow(64, b'e', b"refs/tags/release"));
    assert!(ref_rows(&raw).is_err());
}

#[test]
fn malformed_ref_roots_are_not_sent_as_revision_arguments() {
    for (digit, name) in [
        (b'0', b"refs/heads/main".as_slice()),
        (b'G', b"refs/heads/main"),
        (b'a', b"--exclude=refs/heads/main"),
        (b'a', b"refs/heads/trailing\0unexpected"),
    ] {
        assert!(ref_rows(&refrow(40, digit, name)).is_err());
    }
}

#[test]
fn ref_without_terminal_record_separator_is_incomplete() {
    let mut row = refrow(40, b'a', b"refs/tags/keep");
    row.pop();
    assert!(ref_rows(&row).is_err());
}

#[test]
fn ref_metadata_has_a_per_line_budget() {
    let mut name = b"refs/heads/".to_vec();
    name.extend(vec![b'x'; LINE_LIMIT]);
    assert!(ref_rows(&refrow(40, b'a', &name))
        .unwrap_err()
        .contains("limit"));
}

#[test]
fn reachability_overlap_uses_inclusion_exclusion_not_object_count_subtraction() {
    let r = combine(2, 4, 1200, 900, 1400).unwrap();
    assert_eq!(r.shared_reachable_bytes, 700);
    assert_eq!(r.agent_exclusive_bytes, 500);
    assert_eq!(r.agent_ref_count, 2);
    assert_eq!(r.other_ref_count, 4);
}

#[test]
fn shares_are_not_generated_from_an_inconsistent_union() {
    assert!(combine(1, 1, 1200, 900, 1000).is_err());
    assert!(combine(1, 1, 1200, 900, 2200).is_err());
}

#[test]
fn reachability_arithmetic_does_not_overflow_at_large_counters() {
    let r = combine(1, 1, u64::MAX, u64::MAX, u64::MAX).unwrap();
    assert_eq!(r.shared_reachable_bytes, u64::MAX);
    assert_eq!(r.agent_exclusive_bytes, 0);
}

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);
impl Fixture {
    fn new(object_format: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!(
            "git-disk-collector-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&root).unwrap();
        let fixture = Fixture(root);
        fixture.run(
            &[
                "init",
                "-q",
                "--initial-branch=main",
                &format!("--object-format={object_format}"),
            ],
            None,
        );
        fixture
    }

    fn dir(&self) -> PathBuf {
        self.0.join(".git")
    }

    fn run(&self, args: &[&str], input: Option<&[u8]>) -> String {
        let mut cmd = git_environment();
        cmd.current_dir(&self.0)
            .envs([
                ("GIT_AUTHOR_NAME", "Synthetic Fixture"),
                ("GIT_AUTHOR_EMAIL", "fixture@example.invalid"),
                ("GIT_COMMITTER_NAME", "Synthetic Fixture"),
                ("GIT_COMMITTER_EMAIL", "fixture@example.invalid"),
                ("GIT_AUTHOR_DATE", "2000-01-01T00:00:00Z"),
                ("GIT_COMMITTER_DATE", "2000-01-01T00:00:00Z"),
            ])
            .args(args);
        String::from_utf8(execute(cmd, input, 64 * 1024).unwrap())
            .unwrap()
            .trim_end()
            .to_string()
    }

    fn blob(&self, body: &[u8]) -> String {
        self.run(&["hash-object", "-w", "--stdin"], Some(body))
    }
    fn set(&self, name: &str, oid: &str) {
        self.run(&["update-ref", name, oid], None);
    }

    fn commit(&self, body: &[u8], parent: Option<&str>) -> String {
        let oid = self.blob(body);
        let tree = self.run(
            &["mktree"],
            Some(format!("100644 blob {oid}\tfixture.txt\n").as_bytes()),
        );
        let mut args = vec!["commit-tree", &tree];
        if let Some(parent) = parent {
            args.extend(["-p", parent]);
        }
        args.extend(["-m", "synthetic"]);
        self.run(&args, None)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn native_unborn_repositories_still_report_storage_and_zero_reachability() {
    let fixture = Fixture::new("sha1");
    let report = collect(&fixture.dir()).unwrap();
    assert_eq!(report.counts.loose_count, 0);
    assert_eq!(report.reachability, Some(Reachability::default()));
    assert!(report.reachability_error.is_none());
}

#[test]
fn native_sha256_blob_tag_is_counted_as_an_other_ref() {
    let fixture = Fixture::new("sha256");
    let oid = fixture.blob(b"synthetic tagged text");
    assert_eq!(oid.len(), 64);
    fixture.set("refs/tags/blob", &oid);
    let r = collect(&fixture.dir()).unwrap().reachability.unwrap();
    assert_eq!((r.agent_ref_count, r.other_ref_count), (0, 1));
    assert!(r.union_reachable_bytes > 0);
    assert_eq!(r.union_reachable_bytes, r.other_reachable_bytes);
}

#[test]
fn native_three_other_namespaces_keep_ancestors_shared_with_agent_tip() {
    let fixture = Fixture::new("sha1");
    let prior = fixture.commit(b"common fixture", None);
    let tip = fixture.commit(b"unique agent fixture", Some(&prior));
    fixture.set("refs/heads/main", &prior);
    fixture.set("refs/tags/kept", &prior);
    fixture.set("refs/remotes/origin/local-ref-only", &prior);
    fixture.set("refs/codex/turn-diffs/deterministic", &tip);
    let git_dir = fixture.dir();
    let before = read_roots(&git_dir).unwrap();
    let report = collect(&git_dir).unwrap();
    let r = report.reachability.unwrap();
    assert_eq!((r.agent_ref_count, r.other_ref_count), (1, 3));
    assert!(r.shared_reachable_bytes > 0 && r.agent_exclusive_bytes > 0);
    assert_eq!(r.shared_reachable_bytes, r.other_reachable_bytes);
    assert_eq!(r.union_reachable_bytes, r.agent_reachable_bytes);
    assert_eq!(before, read_roots(&git_dir).unwrap());
}

#[test]
fn native_detached_head_only_tip_is_not_mislabeled_as_an_enumerated_ref() {
    let fixture = Fixture::new("sha1");
    let detached = fixture.commit(b"detached only", None);
    fixture.run(&["update-ref", "--no-deref", "HEAD", &detached], None);
    let collection = collect(&fixture.dir()).unwrap();
    assert_eq!(collection.counts.loose_count, 3);
    assert_eq!(collection.reachability, Some(Reachability::default()));
}

#[test]
fn native_absent_ref_objects_are_not_silently_accepted_as_zero() {
    let fixture = Fixture::new("sha1");
    let tag = fixture.blob(b"discarded for this synthetic case");
    fixture.set("refs/codex/turn-diffs/example", &tag);
    fs::remove_file(
        fixture
            .dir()
            .join("objects")
            .join(&tag[..2])
            .join(&tag[2..]),
    )
    .unwrap();
    let report = collect(&fixture.dir()).unwrap();
    assert!(report.reachability.is_none());
    assert!(report.reachability_error.is_some());
}

#[test]
fn native_config_with_an_include_is_rejected_before_external_file_reads() {
    let fixture = Fixture::new("sha1");
    let config = fixture.dir().join("config");
    let mut bytes = fs::read(&config).unwrap();
    bytes.extend_from_slice(b"\n[include]\npath = /nonexistent-git-disk-collector-private-name\n");
    fs::write(config, bytes).unwrap();
    let error = collect(&fixture.dir()).unwrap_err();
    assert!(error.contains("includes"), "{error}");
    assert!(!error.contains("private-name"));
}

#[test]
fn native_alternates_are_rejected_even_when_the_target_does_not_exist() {
    let fixture = Fixture::new("sha1");
    fs::write(
        fixture.dir().join("objects/info/alternates"),
        b"/synthetic-unavailable-path\n",
    )
    .unwrap();
    let error = collect(&fixture.dir()).unwrap_err();
    assert!(error.contains("alternate"));
    assert!(!error.contains("synthetic-unavailable-path"));
}

#[test]
fn git_process_explicitly_disallows_network_prompts_and_optional_locks() {
    let cmd = git_environment();
    let envs = cmd.get_envs().collect::<std::collections::BTreeMap<_, _>>();
    for (name, expected) in [
        ("GIT_NO_LAZY_FETCH", "1"),
        ("GIT_ALLOW_PROTOCOL", ""),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_OPTIONAL_LOCKS", "0"),
        ("GIT_NO_REPLACE_OBJECTS", "1"),
    ] {
        assert_eq!(
            envs.get(OsString::from(name).as_os_str()),
            Some(&Some(OsStr::new(expected)))
        );
    }
}

#[test]
fn literal_root_set_equality_or_containment_skips_only_redundant_walks() {
    // Root bytes have distinct synthetic weights. Duplicate ref names for one OID
    // still count separately while the object walk itself must be performed only once.
    let a = "a".repeat(40);
    let b = "b".repeat(40);
    let c = "c".repeat(40);
    for (agents, others, calls, union, shared) in [
        (vec![&a, &a], vec![&a], 1, 10, 10),
        (vec![&a], vec![&a, &b], 2, 30, 10),
        (vec![&a, &b], vec![&a], 2, 30, 10),
        (vec![&a, &b], vec![&b, &c], 3, 60, 20),
        (vec![&a], vec![&b], 3, 30, 0),
    ] {
        let mut raw = String::new();
        for (scope, list) in [("refs/codex/turn-diffs", &agents), ("refs/tags", &others)] {
            for (n, oid) in list.iter().enumerate() {
                raw.push_str(&format!("{oid}\0{scope}/{n}\n"));
            }
        }
        let roots = ref_rows(raw.as_bytes()).unwrap();
        let mut observed_calls = 0;
        let result = estimate_with(&roots, |input| {
            observed_calls += 1;
            Ok(input
                .split(|&c| c == b'\n')
                .filter(|s| !s.is_empty())
                .map(|s| match s[0] {
                    b'a' => 10,
                    b'b' => 20,
                    b'c' => 30,
                    _ => panic!("unexpected test root"),
                })
                .sum())
        })
        .unwrap();
        assert_eq!(
            (
                observed_calls,
                result.union_reachable_bytes,
                result.shared_reachable_bytes
            ),
            (calls, union, shared)
        );
        assert_eq!(
            (result.agent_ref_count, result.other_ref_count),
            (agents.len() as u64, others.len() as u64)
        );
    }
}
