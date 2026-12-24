mod common;

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

const CLI: &str = env!("CARGO_BIN_EXE_git-disk-detective");
const BUILD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/build.sh");
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Synthetic {
    scratch: PathBuf,
    base: PathBuf,
    repository: PathBuf,
}

impl Synthetic {
    fn new() -> Self {
        let parent = std::env::temp_dir().canonicalize().unwrap();
        let scratch = loop {
            let candidate = parent.join(format!(
                "git-disk-scope-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&candidate) {
                Ok(()) => break candidate,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("could not create synthetic area: {e}"),
            }
        };
        let base = scratch.join("new-fixture");
        let fixture = Self {
            repository: base.join("repo"),
            scratch,
            base,
        };
        assert!(Command::new("sh")
            .arg(common::shell_fixture_path(Path::new(BUILD)))
            .arg(common::shell_fixture_path(&fixture.base))
            .arg("loose")
            .output()
            .unwrap()
            .status
            .success());
        fixture
    }

    fn git_dir(&self) -> PathBuf {
        self.repository.join(".git")
    }

    fn oid(&self, key: &str) -> String {
        let raw = fs::read_to_string(self.base.join("oracle.txt")).unwrap();
        raw.lines()
            .find_map(|line| line.strip_prefix(&format!("{key} ")))
            .unwrap()
            .to_owned()
    }

    fn cli(&self, argument: &Path) -> Command {
        let mut command = Command::new(CLI);
        command
            .current_dir(&self.scratch)
            .arg(argument)
            .args(["--output", "json"]);
        command
    }

    fn report(&self) -> Value {
        decoded(self.cli(&self.repository).output().unwrap())
    }
}

impl Drop for Synthetic {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.scratch);
    }
}

fn decoded(result: Output) -> Value {
    assert!(
        result.status.success(),
        "local fixture failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn hard_links_are_counted_by_apparent_file_length() {
    let s = Synthetic::new();
    let before = s.report();
    let info = s.git_dir().join("objects").join("info");
    fs::create_dir_all(&info).unwrap();
    let original = info.join("fixture-original");
    let alias = info.join("fixture-hard-link");
    let payload = b"data";
    fs::write(&original, payload).unwrap();
    match fs::hard_link(&original, &alias) {
        Ok(()) => {}
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::Unsupported | std::io::ErrorKind::PermissionDenied
            ) =>
        {
            eprintln!("skipping hard-link fixture: hard links unavailable ({error})");
            return;
        }
        Err(error) => panic!("could not create fixture hard link: {error}"),
    }

    let after = s.report();
    assert_eq!(
        after["storage"]["file_count"].as_u64().unwrap(),
        before["storage"]["file_count"].as_u64().unwrap() + 2
    );
    assert_eq!(
        after["storage"]["other_bytes"].as_u64().unwrap(),
        before["storage"]["other_bytes"].as_u64().unwrap() + 2 * payload.len() as u64
    );
    assert_eq!(after["git"]["reachability"], before["git"]["reachability"]);
    for path in [&original, &alias] {
        assert_eq!(fs::read(path).unwrap(), payload);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let a = fs::metadata(&original).unwrap();
        let b = fs::metadata(&alias).unwrap();
        assert_eq!((a.dev(), a.ino()), (b.dev(), b.ino()));
        assert_eq!(a.nlink(), 2);
    }
}

#[test]
fn agent_exclusive_bytes_fall_to_zero_when_an_ordinary_tag_pins_the_same_objects() {
    let s = Synthetic::new();
    let initially = s.report();
    let agent = &initially["git"]["reachability"];
    assert!(agent["agent_exclusive_bytes"].as_u64().unwrap() > 0);
    // A fixture-only loose tag will point at the exact checkpoint commit.
    let tags = s.git_dir().join("refs").join("tags");
    fs::create_dir_all(&tags).unwrap();
    fs::write(
        tags.join("pins-checkpoint"),
        format!("{}\n", s.oid("codex_commit")),
    )
    .unwrap();
    let pinned = s.report();
    let reach = &pinned["git"]["reachability"];
    assert_eq!(reach["agent_exclusive_bytes"], 0);
    assert_eq!(
        reach["shared_reachable_bytes"],
        reach["agent_reachable_bytes"]
    );
    assert_eq!(
        reach["union_reachable_bytes"],
        agent["union_reachable_bytes"]
    );
    assert_eq!(
        pinned["storage"]["loose_object_bytes"],
        initially["storage"]["loose_object_bytes"]
    );
}

#[test]
fn a_detached_head_pointer_is_not_mislabeled_as_an_enumerated_ordinary_ref() {
    let s = Synthetic::new();
    let before = s.report();
    fs::write(
        s.git_dir().join("HEAD"),
        format!("{}\n", s.oid("retired_commit")),
    )
    .unwrap();
    let detached = s.report();
    assert_eq!(
        detached["git"]["reachability"],
        before["git"]["reachability"]
    );
    assert_eq!(detached["git"]["counts"], before["git"]["counts"]);
}

#[test]
fn a_reflog_changes_its_apparent_bytes_but_not_the_named_ref_reachability_estimate() {
    let s = Synthetic::new();
    let before = s.report();
    let logs = s.git_dir().join("logs").join("refs").join("heads");
    fs::create_dir_all(&logs).unwrap();
    let line = format!(
        "{} {} Synthetic <fixture@example.invalid> 978307200 +0000\tfixture reflog\n",
        s.oid("retired_commit"),
        s.oid("base_commit")
    );
    fs::write(logs.join("main"), line.as_bytes()).unwrap();
    let after = s.report();
    assert_eq!(
        after["storage"]["reflog_bytes"].as_u64().unwrap(),
        before["storage"]["reflog_bytes"].as_u64().unwrap() + line.len() as u64
    );
    assert_eq!(after["git"]["reachability"], before["git"]["reachability"]);
}

#[test]
fn inherited_git_repository_and_config_overrides_do_not_change_explicit_output() {
    let s = Synthetic::new();
    let baseline = s.report();
    let nonexistent = s.scratch.join("ambient-canary");
    let output = s
        .cli(&s.repository)
        .env("GIT_DIR", &nonexistent)
        .env("GIT_COMMON_DIR", &nonexistent)
        .env("GIT_OBJECT_DIRECTORY", &nonexistent)
        .env("GIT_CONFIG_GLOBAL", &nonexistent)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.bare")
        .env("GIT_CONFIG_VALUE_0", "not-a-valid-boolean")
        .output()
        .unwrap();
    assert_eq!(decoded(output), baseline);
}

#[test]
fn explicit_relative_path_in_another_cwd_reports_the_same_synthetic_store() {
    let s = Synthetic::new();
    fs::create_dir(s.base.join("empty-caller")).unwrap();
    let relative = s
        .cli(Path::new("../repo"))
        .current_dir(s.base.join("empty-caller"))
        .output()
        .unwrap();
    assert_eq!(decoded(relative), s.report());
}

#[test]
fn external_config_include_is_refused_without_exposing_its_path() {
    let s = Synthetic::new();
    let include = s.base.join("include-private-canary.txt");
    let sentinel = "not a syntactically valid configuration.\n";
    fs::write(&include, sentinel).unwrap();
    let config = s.git_dir().join("config");
    let mut contents = fs::read_to_string(&config).unwrap();
    contents.push_str("\n[include]\n\tpath = ../../include-private-canary.txt\n");
    fs::write(config, contents).unwrap();
    let result = s.cli(&s.repository).output().unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&result.stderr).contains("include-private-canary"));
    assert_eq!(fs::read_to_string(include).unwrap(), sentinel);
}
