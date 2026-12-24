mod common;

use git_disk_detective::scan::scan;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

const BIN: &str = env!("CARGO_BIN_EXE_git-disk-detective");
const RECIPE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/build.sh");
static SERIAL: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    dir: PathBuf,
    root: PathBuf,
    repo: PathBuf,
    git_dir: PathBuf,
}
impl Fixture {
    fn new(layout: &str) -> Self {
        // macOS TMPDIR may have symbolic path components; fixture canonicalizes
        // only the system temporary root before creating its own new directory.
        let temp = std::env::temp_dir().canonicalize().unwrap();
        let dir = loop {
            let path = temp.join(format!(
                "git-disk-detective-test-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => break path,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("fixture dir: {e}"),
            }
        };
        let root = dir.join("fixture with spaces");
        let repo = root.join("repo");
        let git_dir = if layout == "bare" {
            repo.clone()
        } else {
            repo.join(".git")
        };
        let fixture = Self {
            dir,
            root,
            repo,
            git_dir,
        };
        let result = Command::new("sh")
            .arg(common::shell_fixture_path(Path::new(RECIPE)))
            .arg(common::shell_fixture_path(&fixture.root))
            .arg(layout)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "building fixture: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        fixture
    }

    fn cli(&self, path: &Path, output: &str) -> Output {
        Command::new(BIN)
            .arg(path)
            .args(["--output", output])
            .current_dir(&self.dir)
            .output()
            .unwrap()
    }

    fn json(&self, path: &Path) -> Value {
        let out = self.cli(path, "json");
        assert!(
            out.status.success(),
            "report failure: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn oracle(&self) -> HashMap<String, String> {
        fs::read_to_string(self.root.join("oracle.txt"))
            .unwrap()
            .lines()
            .map(|line| {
                let (k, v) = line.split_once(' ').unwrap();
                (k.to_owned(), v.to_owned())
            })
            .collect()
    }

    fn file_len(&self, relative_path: &str) -> u64 {
        fs::metadata(self.git_dir.join(relative_path))
            .unwrap()
            .len()
    }

    fn loose_len(&self, oid: &str) -> u64 {
        let (fanout, file) = oid.split_at(2);
        self.file_len(&format!("objects/{fanout}/{file}"))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum FileIdentity {
    Dir {
        modified: SystemTime,
        readonly: bool,
    },
    File {
        data: Vec<u8>,
        modified: SystemTime,
        readonly: bool,
    },
    Link {
        target: PathBuf,
        modified: SystemTime,
    },
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, FileIdentity> {
    fn recurse(root: &Path, current: &Path, map: &mut BTreeMap<PathBuf, FileIdentity>) {
        let m: Metadata = fs::symlink_metadata(current).unwrap();
        let modified = m.modified().unwrap();
        let readonly = m.permissions().readonly();
        let key = current.strip_prefix(root).unwrap().to_owned();
        if m.is_dir() {
            map.insert(key, FileIdentity::Dir { modified, readonly });
            for child in fs::read_dir(current).unwrap() {
                recurse(root, &child.unwrap().path(), map);
            }
        } else if m.file_type().is_symlink() {
            map.insert(
                key,
                FileIdentity::Link {
                    target: fs::read_link(current).unwrap(),
                    modified,
                },
            );
        } else {
            map.insert(
                key,
                FileIdentity::File {
                    data: fs::read(current).unwrap(),
                    modified,
                    readonly,
                },
            );
        }
    }
    let mut map = BTreeMap::new();
    recurse(root, root, &mut map);
    map
}

#[test]
fn normal_repo_counts_nine_exact_loose_file_lengths() {
    let f = Fixture::new("loose");
    let oracle = f.oracle();
    assert_eq!(oracle.len(), 9);
    let expected = oracle.values().map(|oid| f.loose_len(oid)).sum::<u64>();
    assert_eq!(scan(&f.repo).unwrap().storage.loose_object_bytes, expected);
}

#[test]
fn worktree_contents_and_empty_directories_do_not_add_to_git_inventory() {
    let f = Fixture::new("loose");
    let original = scan(&f.repo).unwrap().storage;
    fs::write(
        f.repo.join("untracked.txt"),
        b"changed unrelated worktree file",
    )
    .unwrap();
    fs::create_dir(f.git_dir.join("objects/cc")).unwrap();
    assert_eq!(scan(&f.repo).unwrap().storage, original);
}

#[test]
fn synthetic_temporary_files_stay_disjoint_from_lfs_and_other_bytes() {
    let f = Fixture::new("loose");
    let storage = scan(&f.repo).unwrap().storage;
    assert_eq!(
        storage.temporary_bytes,
        f.file_len("objects/pack/tmp_pack_fixture") + f.file_len("objects/fixture.tmp")
    );
    assert_eq!(storage.lfs_bytes, f.file_len("lfs/objects/4a/3f/fixture"));
    fs::write(f.git_dir.join("tmp_outside_objects"), b"1234").unwrap();
    let later = scan(&f.repo).unwrap().storage;
    assert_eq!(storage.temporary_bytes, later.temporary_bytes);
    assert_eq!(
        storage.other_bytes - later.other_bytes,
        b"unrelated temp-looking file\n".len() as u64 - 4
    );
}

#[test]
fn direct_git_directory_matches_the_checkout_it_belongs_to() {
    let f = Fixture::new("loose");
    assert_eq!(scan(&f.repo).unwrap(), scan(&f.git_dir).unwrap());
}

#[test]
fn bare_repo_exposes_no_checkout_and_cli_counts_its_own_objects() {
    let f = Fixture::new("bare");
    assert!(!f.repo.join(".git").exists());
    let json = f.json(&f.repo);
    assert_eq!(json["git"]["counts"]["loose_count"], 9);
    assert_eq!(json["git"]["reachability"]["agent_ref_count"], 1);
}

#[test]
fn packed_object_and_index_bytes_equal_exact_lengths_and_pack_refs_are_seen() {
    let f = Fixture::new("packed");
    assert!(f.git_dir.join("packed-refs").is_file());
    let mut expected_pack = 0;
    let mut expected_idx = 0;
    for item in fs::read_dir(f.git_dir.join("objects/pack")).unwrap() {
        let item = item.unwrap();
        match item.path().extension().and_then(|ext| ext.to_str()) {
            Some("pack") => expected_pack += item.metadata().unwrap().len(),
            Some("idx") => expected_idx += item.metadata().unwrap().len(),
            _ => (),
        }
    }
    assert!(expected_pack > 0 && expected_idx > 0);
    let json = f.json(&f.repo);
    assert_eq!(json["storage"]["pack_bytes"], expected_pack);
    assert_eq!(json["storage"]["pack_index_bytes"], expected_idx);
    assert_eq!(json["git"]["counts"]["in_pack"], 6);
    assert_eq!(json["git"]["reachability"]["agent_ref_count"], 1);
    assert_eq!(json["git"]["reachability"]["other_ref_count"], 2);
}

#[test]
fn real_linked_worktree_pointer_is_not_resolved_to_main_metadata() {
    let f = Fixture::new("linked");
    let linked = f.root.join("linked");
    assert!(linked.join(".git").is_file());
    let before = snapshot(&f.dir);
    assert!(scan(&linked).unwrap_err().contains("linked worktrees"));
    assert_eq!(f.cli(&linked, "json").status.code(), Some(2));
    assert_eq!(snapshot(&f.dir), before);
}

#[test]
fn alternate_store_marker_does_not_resolve_or_scan_its_target() {
    let f = Fixture::new("loose");
    fs::write(
        f.git_dir.join("objects/info/alternates"),
        "../../../unused-store\n",
    )
    .unwrap();
    assert!(scan(&f.repo)
        .unwrap_err()
        .contains("alternate Git object stores"));
}

#[test]
fn promisor_marker_rejects_partial_data_before_any_git_query() {
    let f = Fixture::new("loose");
    fs::write(f.git_dir.join("objects/pack/pack-test.promisor"), b"").unwrap();
    assert!(scan(&f.repo).unwrap_err().contains("promisor"));
    let result = f.cli(&f.repo, "json");
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
}

#[cfg(unix)]
#[test]
fn rejected_pack_symlink_does_not_expose_path_or_change_synthetic_sentinel() {
    let f = Fixture::new("symlinks");
    let before = snapshot(&f.dir);
    assert!(scan(&f.repo).unwrap_err().contains("symlink"));
    let result = f.cli(&f.repo, "json");
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(!error.contains("sentinel.txt"));
    assert!(!error.contains(f.root.to_str().unwrap()));
    assert_eq!(snapshot(&f.dir), before);
}

#[cfg(unix)]
#[test]
fn symlink_ancestor_is_not_followed_even_when_final_repo_is_real() {
    let f = Fixture::new("loose");
    let synthetic_alias = f.dir.join("alias");
    std::os::unix::fs::symlink(&f.root, &synthetic_alias).unwrap();
    assert!(scan(&synthetic_alias.join("repo"))
        .unwrap_err()
        .contains("symlink"));
}

#[test]
fn scanner_fails_closed_when_metadata_depth_bound_is_reached() {
    let f = Fixture::new("loose");
    let mut deep = f.git_dir.join("objects/info");
    for _ in 0..40 {
        deep.push("sub");
    }
    fs::create_dir_all(deep).unwrap();
    assert!(scan(&f.repo).unwrap_err().contains("depth limit"));
}

#[test]
fn direct_cli_distinguishes_shared_protected_objects_and_deleted_ref_storage() {
    let f = Fixture::new("loose");
    let oracle = f.oracle();
    let sum = |keys: &[&str]| {
        keys.iter()
            .map(|key| f.loose_len(&oracle[*key]))
            .sum::<u64>()
    };
    let shared = sum(&["shared", "base_tree", "base_commit"]);
    let exclusive = sum(&["codex_blob", "codex_tree", "codex_commit"]);
    let retired = sum(&["retired_blob", "retired_tree", "retired_commit"]);
    let json = f.json(&f.repo);
    let refs = &json["git"]["reachability"];
    assert_eq!(refs["other_ref_count"], 2);
    assert_eq!(refs["shared_reachable_bytes"], shared);
    assert_eq!(refs["agent_exclusive_bytes"], exclusive);
    assert_eq!(refs["union_reachable_bytes"], shared + exclusive);
    assert_eq!(
        json["storage"]["loose_object_bytes"],
        shared + exclusive + retired
    );
}

#[test]
fn three_user_report_modes_are_exactly_read_only_for_git_and_fixture_files() {
    let f = Fixture::new("packed");
    let before = snapshot(&f.dir);
    for mode in ["text", "json", "html"] {
        let out = f.cli(&f.repo, mode);
        assert!(
            out.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!out.stdout.is_empty());
    }
    assert_eq!(snapshot(&f.dir), before);
}
