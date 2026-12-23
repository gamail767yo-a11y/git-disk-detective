use crate::types::{Collection, GitCounts, Reachability, RefTargets};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const CONFIG_OUTPUT_MAX: usize = 128 * 1024;
const COUNTS_OUTPUT_MAX: usize = 16 * 1024;
const REFS_OUTPUT_MAX: usize = 2 * 1024 * 1024;
const REF_LIMIT: usize = 20_000;
const LINE_LIMIT: usize = 4096;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(35);
const AGENT_REF: &[u8] = b"refs/codex/turn-diffs";

fn null_location() -> &'static str {
    if cfg!(windows) {
        "NUL"
    } else {
        "/dev/null"
    }
}

fn git_environment() -> Command {
    let mut command = Command::new("git");
    command.env_clear();
    for key in ["PATH", "PATHEXT", "SystemRoot", "WINDIR"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", null_location())
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_REF_PARANOIA", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .args([
            "--no-pager",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
        ]);
    command
}

fn git_in(git_dir: &Path) -> Command {
    let mut command = git_environment();
    command.arg("--git-dir").arg(git_dir);
    command
}

fn stop_process(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Read only bounded Git metadata output. Stderr may contain local filenames, so never capture it.
fn execute(
    mut command: Command,
    input: Option<&[u8]>,
    limit: usize,
) -> Result<Vec<u8>, &'static str> {
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    let mut child = command.spawn().map_err(|_| "Could not start Git.")?;
    let output = child.stdout.take().expect("piped stdout");
    let stdin = child.stdin.take();
    let start = Instant::now();

    thread::scope(|scope| {
        let writer = scope.spawn(move || -> Result<(), ()> {
            if let (Some(mut stream), Some(bytes)) = (stdin, input) {
                stream.write_all(bytes).map_err(|_| ())?;
            }
            Ok(())
        });
        let (send, receive) = mpsc::sync_channel(1);
        scope.spawn(move || {
            let mut bytes = Vec::with_capacity(limit.min(4096));
            let result = output.take((limit + 1) as u64).read_to_end(&mut bytes);
            let _ = send.send(result.map(|_| bytes));
        });

        let mut result = None;
        let mut status: Option<ExitStatus> = None;
        loop {
            if result.is_none() {
                match receive.recv_timeout(Duration::from_millis(10)) {
                    Ok(Ok(bytes)) if bytes.len() <= limit => result = Some(bytes),
                    Ok(Ok(_)) => {
                        stop_process(&mut child);
                        return Err("Git output exceeded the inspection limit.");
                    }
                    Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        stop_process(&mut child);
                        return Err("Could not read complete Git output.");
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            } else if status.is_none() {
                thread::sleep(Duration::from_millis(10));
            }

            if status.is_none() {
                status = match child.try_wait() {
                    Ok(status) => status,
                    Err(_) => {
                        stop_process(&mut child);
                        return Err("Could not wait for Git.");
                    }
                };
            }
            if let (Some(exit), Some(_)) = (status, &result) {
                let written = writer.join().map_err(|_| "Could not send Git input.")?;
                if !exit.success() || written.is_err() {
                    return Err("Git could not complete a local metadata command.");
                }
                return Ok(result.expect("collected result"));
            }
            if start.elapsed() >= COMMAND_TIMEOUT {
                stop_process(&mut child);
                return Err("Git exceeded the metadata command time limit.");
            }
        }
    })
}

fn config_mentions_includes(output: &[u8]) -> bool {
    output.split(|b| *b == 0).any(|key| {
        let key = key.to_ascii_lowercase();
        key == b"include.path" || (key.starts_with(b"includeif.") && key.ends_with(b".path"))
    })
}

/// Read a config file by exact name with includes explicitly disabled before other Git built-ins.
fn audit_config(path: &Path) -> Result<(), &'static str> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.file_type().is_file() || meta.len() > CONFIG_OUTPUT_MAX as u64 => {
            return Err("Repository configuration is not a supported regular file.");
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err("Could not inspect repository configuration metadata."),
        Ok(_) => {}
    }
    // An explicit inert git-dir prevents discovery from the caller’s unrelated CWD.
    let mut command = git_in(Path::new(null_location()));
    command
        .args(["config", "--no-includes", "--null", "--name-only", "--file"])
        .arg(path)
        .arg("--list");
    let keys = execute(command, None, CONFIG_OUTPUT_MAX)?;
    if config_mentions_includes(&keys) {
        return Err(
            "Repository configuration includes another file; local-only inspection was not run.",
        );
    }
    Ok(())
}

fn path_present(path: &Path) -> Result<bool, &'static str> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err("Could not inspect local Git metadata."),
    }
}

fn number(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

fn count_rows(output: &[u8]) -> Result<GitCounts, &'static str> {
    const BAD: &str = "Unexpected Git count-objects format.";
    let fields: [&[u8]; 8] = [
        b"count",
        b"size",
        b"in-pack",
        b"packs",
        b"size-pack",
        b"prune-packable",
        b"garbage",
        b"size-garbage",
    ];
    let mut values = [None; 8];
    let body = output.strip_suffix(b"\n").unwrap_or(output);
    for row in body.split(|b| *b == b'\n') {
        let colon = row.iter().position(|b| *b == b':').ok_or(BAD)?;
        let (field, tail) = row.split_at(colon);
        if field == b"alternate" {
            return Err("Alternate Git object stores are outside this local-only scan.");
        }
        let Some(index) = fields.iter().position(|key| *key == field) else {
            continue;
        };
        let value = number(tail.strip_prefix(b": ").ok_or(BAD)?).ok_or(BAD)?;
        if values[index].replace(value).is_some() {
            return Err(BAD);
        }
    }
    let [Some(loose_count), Some(loose_kib), Some(in_pack), Some(packs), Some(pack_kib), Some(prune_packable), Some(garbage_count), Some(garbage_kib)] =
        values
    else {
        return Err(BAD);
    };
    Ok(GitCounts {
        loose_count,
        loose_kib,
        in_pack,
        packs,
        pack_kib,
        prune_packable,
        garbage_count,
        garbage_kib,
    })
}

#[derive(Debug, PartialEq, Eq)]
struct RefRoots {
    agent: BTreeSet<Vec<u8>>,
    other: BTreeSet<Vec<u8>>,
    agent_count: u64,
    other_count: u64,
    agent_ref_multiplicity: BTreeMap<Vec<u8>, u64>,
    other_ref_multiplicity: BTreeMap<Vec<u8>, u64>,
}

fn is_agent_ref(name: &[u8]) -> bool {
    name == AGENT_REF
        || name
            .strip_prefix(AGENT_REF)
            .is_some_and(|suffix| suffix.starts_with(b"/") && suffix.len() > 1)
}

fn ref_rows(output: &[u8]) -> Result<RefRoots, &'static str> {
    let mut roots = RefRoots {
        agent: BTreeSet::new(),
        other: BTreeSet::new(),
        agent_count: 0,
        other_count: 0,
        agent_ref_multiplicity: BTreeMap::new(),
        other_ref_multiplicity: BTreeMap::new(),
    };
    if output.is_empty() {
        return Ok(roots);
    }
    const BAD: &str = "Unexpected Git ref enumeration format.";
    let mut length = None;
    let mut names = BTreeSet::new();
    let body = output.strip_suffix(b"\n").ok_or(BAD)?;
    for (i, line) in body.split(|x| *x == b'\n').enumerate() {
        if i >= REF_LIMIT || line.len() > LINE_LIMIT {
            return Err("Git refs exceeded the inspection limit.");
        }
        let sep = line.iter().position(|v| *v == 0).ok_or(BAD)?;
        let (oid, raw_name) = line.split_at(sep);
        let name = &raw_name[1..];
        if !matches!(oid.len(), 40 | 64)
            || length.is_some_and(|len| len != oid.len())
            || oid
                .iter()
                .any(|v| !v.is_ascii_digit() && !matches!(v, b'a'..=b'f'))
            || oid.iter().all(|v| *v == b'0')
            || !name.starts_with(b"refs/")
            || name.len() <= b"refs/".len()
            || name.iter().any(|v| *v <= b' ' || *v == 127)
            || !names.insert(name)
        {
            return Err(BAD);
        }
        length = Some(oid.len());
        if is_agent_ref(name) {
            roots.agent_count += 1;
            roots.agent.insert(oid.to_vec());
            *roots
                .agent_ref_multiplicity
                .entry(oid.to_vec())
                .or_insert(0) += 1;
        } else {
            roots.other_count += 1;
            roots.other.insert(oid.to_vec());
            *roots
                .other_ref_multiplicity
                .entry(oid.to_vec())
                .or_insert(0) += 1;
        }
    }
    Ok(roots)
}

fn reach_input<'a>(oids: impl Iterator<Item = &'a Vec<u8>>) -> Vec<u8> {
    let mut bytes = Vec::new();
    for oid in oids {
        bytes.extend_from_slice(oid);
        bytes.push(b'\n');
    }
    bytes
}

fn read_roots(git_dir: &Path) -> Result<Vec<u8>, &'static str> {
    let mut command = git_in(git_dir);
    command.args(["for-each-ref", "--format=%(objectname)%00%(refname)"]);
    execute(command, None, REFS_OUTPUT_MAX)
}

fn reachable_bytes(git_dir: &Path, input: &[u8]) -> Result<u64, &'static str> {
    if input.is_empty() {
        return Ok(0);
    }
    let mut command = git_in(git_dir);
    command.args([
        "rev-list",
        "--objects",
        "--disk-usage",
        "--missing=error",
        "--stdin",
        "--",
    ]);
    let out = execute(command, Some(input), 128)?;
    number(out.strip_suffix(b"\n").unwrap_or(&out))
        .ok_or("Unexpected Git rev-list disk-usage format.")
}

fn inspect_direct_targets(git_dir: &Path, refs: &RefRoots) -> Result<RefTargets, &'static str> {
    let oids: Vec<_> = refs.agent.union(&refs.other).collect();
    if oids.is_empty() {
        return Ok(RefTargets::default());
    }
    let mut command = git_in(git_dir);
    command.args(["cat-file", "--batch-check=%(objectname) %(objecttype)"]);
    let input = reach_input(oids.iter().copied());
    let output = execute(command, Some(&input), REFS_OUTPUT_MAX)?;
    target_rows(refs, &oids, &output)
}

fn target_rows(
    refs: &RefRoots,
    order: &[&Vec<u8>],
    output: &[u8],
) -> Result<RefTargets, &'static str> {
    const FORMAT: &str = "Unexpected Git direct-target metadata output.";
    let body = output.strip_suffix(b"\n").ok_or(FORMAT)?;
    let mut lines = body.split(|&x| x == b'\n');
    let mut targets = RefTargets {
        agent_refs_checked: refs.agent_count,
        other_refs_checked: refs.other_count,
        ..RefTargets::default()
    };
    for oid in order {
        let row = lines.next().ok_or(FORMAT)?;
        let outcome = row
            .strip_prefix(oid.as_slice())
            .and_then(|r| r.strip_prefix(b" "))
            .ok_or(FORMAT)?;
        match outcome {
            b"missing" => {
                // Git receives each distinct object once, but metrics count refs.
                targets.agent_missing_targets += refs
                    .agent_ref_multiplicity
                    .get(oid.as_slice())
                    .copied()
                    .unwrap_or(0);
                targets.other_missing_targets += refs
                    .other_ref_multiplicity
                    .get(oid.as_slice())
                    .copied()
                    .unwrap_or(0);
            }
            b"commit" | b"tree" | b"tag" | b"blob" => {}
            _ => return Err(FORMAT),
        }
    }
    if lines.next().is_some() {
        return Err(FORMAT);
    }
    Ok(targets)
}

fn estimate(git_dir: &Path, refs: &RefRoots) -> Result<Reachability, &'static str> {
    estimate_with(refs, |input| reachable_bytes(git_dir, input))
}

fn estimate_with(
    refs: &RefRoots,
    mut measure_bytes: impl FnMut(&[u8]) -> Result<u64, &'static str>,
) -> Result<Reachability, &'static str> {
    let agent = measure_bytes(&reach_input(refs.agent.iter()))?;
    if refs.agent == refs.other {
        // Identical object roots need one measurement; ref name counts can still differ.
        return combine(refs.agent_count, refs.other_count, agent, agent, agent);
    }
    let other = measure_bytes(&reach_input(refs.other.iter()))?;
    // Only literal root-set containment proves the union equals one input here.
    // Never infer containment from equal byte counts, ancestry, or any shared root.
    let union = match refs.agent.len().cmp(&refs.other.len()) {
        std::cmp::Ordering::Less if refs.agent.is_subset(&refs.other) => other,
        std::cmp::Ordering::Greater if refs.other.is_subset(&refs.agent) => agent,
        _ => measure_bytes(&reach_input(refs.agent.union(&refs.other)))?,
    };
    combine(refs.agent_count, refs.other_count, agent, other, union)
}

fn measure(
    git_dir: &Path,
) -> Result<(Option<RefTargets>, Result<Reachability, &'static str>), &'static str> {
    let snapshot = read_roots(git_dir)?;
    let refs = ref_rows(&snapshot)?;
    let targets = inspect_direct_targets(git_dir, &refs).ok();
    let reach = if targets
        .as_ref()
        .is_some_and(|t| t.agent_missing_targets != 0 || t.other_missing_targets != 0)
    {
        Err("At least one enumerated ref directly targets a missing object.")
    } else {
        estimate(git_dir, &refs)
    };
    if read_roots(git_dir)? != snapshot {
        return Err("Git refs changed during measurement; no ref evidence was reported.");
    }
    Ok((targets, reach))
}

fn combine(
    agent_ref_count: u64,
    other_ref_count: u64,
    agent: u64,
    other: u64,
    union: u64,
) -> Result<Reachability, &'static str> {
    let sum = u128::from(agent) + u128::from(other);
    if union < agent.max(other) || u128::from(union) > sum {
        return Err("Git ref estimates are inconsistent; the object store may have changed.");
    }
    let shared = (sum - u128::from(union)) as u64;
    Ok(Reachability {
        agent_ref_count,
        other_ref_count,
        agent_reachable_bytes: agent,
        other_reachable_bytes: other,
        union_reachable_bytes: union,
        shared_reachable_bytes: shared,
        agent_exclusive_bytes: union - other,
    })
}

/// Scan a known local Git metadata directory with no worktree operations or network transports.
pub fn collect(git_dir: &Path) -> Result<Collection, String> {
    if git_dir.as_os_str() == OsStr::new("") {
        return Err("Expected a local Git metadata directory.".into());
    }
    // Do not read alternates or a common-dir redirect, even if they only point locally.
    for metadata in [
        "commondir",
        "objects/info/alternates",
        "objects/info/http-alternates",
    ] {
        if path_present(&git_dir.join(metadata))? {
            return Err(
                "Redirected or alternate Git object stores are outside this local-only scan."
                    .into(),
            );
        }
    }
    audit_config(&git_dir.join("config"))?;
    audit_config(&git_dir.join("config.worktree"))?;

    let mut command = git_in(git_dir);
    command.args(["count-objects", "-v"]);
    let counts = count_rows(&execute(command, None, COUNTS_OUTPUT_MAX)?)?;
    let (ref_targets, reach) = match measure(git_dir) {
        Ok((targets, reach)) => (targets, reach),
        Err(error) => (None, Err(error)),
    };
    let (reachability, reachability_error) = match reach {
        Ok(reach) => (Some(reach), None),
        Err(error) => (None, Some(error.into())),
    };
    Ok(Collection {
        counts,
        reachability,
        ref_targets,
        reachability_error,
    })
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
