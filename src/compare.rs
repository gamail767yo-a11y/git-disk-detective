//! Compare two saved, aggregate-only reports. No Git subprocess or repository access.
use git_disk_detective::types::{GitCounts, Reachability, RefTargets, Storage};
use serde::{Deserialize, Deserializer};
use std::{fmt::Write, fs, io::Read, path::Path};

const LIMIT: u64 = 128 * 1024;
const BAD: &str = "Invalid or incompatible snapshot: expected a supported schema-v1 Git Disk Detective report with matching units and scope.";
const FILE: &str = "Could not read a regular local snapshot file (128 KiB maximum).";

// A JSON null means not measured. An absent required key is not a measurement.
fn nullable<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Measurement {
    inventory_unit: String,
    git_count_size_unit: String,
    ref_size_unit: String,
    scope: String,
    scope_includes_descendants: bool,
    raw_paths_or_ref_names_included: bool,
    cleanup_performed: bool,
    reclaimable_space_estimated: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Git {
    #[serde(rename = "counts")]
    _counts: GitCounts,
    #[serde(deserialize_with = "nullable")]
    reachability: Option<Reachability>,
    reachability_status: String,
    #[serde(deserialize_with = "nullable")]
    reachability_error: Option<String>,
    #[serde(deserialize_with = "nullable")]
    ref_targets: Option<RefTargets>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    schema_version: u32,
    storage: Storage,
    git: Git,
    measurement: Measurement,
    #[serde(rename = "notes")]
    _notes: Vec<String>,
}

impl Snapshot {
    fn read(path: &Path) -> Result<Self, &'static str> {
        let valid = |m: &fs::Metadata| m.is_file() && m.len() <= LIMIT;
        // Like repository inspection, input paths must be stable and user-controlled.
        // Do not treat this metadata check as an atomic open in a hostile directory.
        let original = fs::symlink_metadata(path).map_err(|_| FILE)?;
        if !valid(&original) {
            return Err(FILE);
        }
        let f = fs::File::open(path).map_err(|_| FILE)?;
        let opened = f.metadata().map_err(|_| FILE)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if (original.dev(), original.ino()) != (opened.dev(), opened.ino()) {
                return Err(FILE);
            }
        }
        if !valid(&opened) {
            return Err(FILE);
        }
        let mut buf = Vec::new();
        f.take(LIMIT + 1).read_to_end(&mut buf).map_err(|_| FILE)?;
        if buf.len() as u64 > LIMIT {
            return Err(FILE);
        }
        // Serde-derived structs also accept positional arrays; snapshots use named objects.
        // Validate shape first, then deserialize the original bytes (detects duplicate keys).
        {
            let root: serde_json::Value = serde_json::from_slice(&buf).map_err(|_| BAD)?;
            if ["/storage", "/measurement", "/git", "/git/counts"]
                .iter()
                .any(|key| !root.pointer(key).is_some_and(|v| v.is_object()))
                || ["/git/reachability", "/git/ref_targets"].iter().any(|key| {
                    root.pointer(key)
                        .is_some_and(|v| !v.is_null() && !v.is_object())
                })
            {
                return Err(BAD);
            }
        }
        let s: Snapshot = serde_json::from_slice(&buf).map_err(|_| BAD)?;
        let m = &s.measurement;
        if s.schema_version != 1
            || m.inventory_unit != "apparent_bytes"
            || m.git_count_size_unit != "reported_kib"
            || m.ref_size_unit != "git_object_storage_estimate_bytes"
            || m.scope != "refs/codex/turn-diffs"
            || !m.scope_includes_descendants
            || m.raw_paths_or_ref_names_included
            || m.cleanup_performed
            || m.reclaimable_space_estimated
        {
            return Err(BAD);
        }
        match (
            &s.git.reachability,
            s.git.reachability_status.as_str(),
            &s.git.reachability_error,
        ) {
            (Some(_), "measured", None) | (None, "unavailable", Some(_)) => (),
            _ => return Err(BAD),
        }
        if let Some(r) = &s.git.reachability {
            let union = u128::from(r.union_reachable_bytes);
            if r.union_reachable_bytes < r.agent_reachable_bytes
                || r.union_reachable_bytes < r.other_reachable_bytes
                || union + u128::from(r.shared_reachable_bytes)
                    != u128::from(r.agent_reachable_bytes) + u128::from(r.other_reachable_bytes)
                || union
                    != u128::from(r.other_reachable_bytes) + u128::from(r.agent_exclusive_bytes)
            {
                return Err(BAD);
            }
        }
        if let Some(h) = &s.git.ref_targets {
            if h.agent_missing_targets > h.agent_refs_checked
                || h.other_missing_targets > h.other_refs_checked
                || s.git.reachability.as_ref().is_some_and(|r| {
                    h.agent_missing_targets != 0
                        || h.other_missing_targets != 0
                        || h.agent_refs_checked != r.agent_ref_count
                        || h.other_refs_checked != r.other_ref_count
                })
            {
                return Err(BAD);
            }
        }
        Ok(s)
    }
}

fn row(out: &mut String, name: &str, a: Option<i128>, b: Option<i128>) {
    let value = |n: Option<i128>| n.map_or_else(|| "unknown".into(), |n| n.to_string());
    let delta = a.zip(b).map_or_else(
        || "unknown".into(),
        |(x, y)| {
            if x == y {
                "0".into()
            } else {
                format!("{:+}", y - x)
            }
        },
    );
    writeln!(out, "{name}: {} -> {} (delta {delta})", value(a), value(b)).unwrap();
}

pub(crate) fn files(
    before: &Path,
    after: &Path,
    include_ref_targets: bool,
) -> Result<String, &'static str> {
    let a = Snapshot::read(before)?;
    let b = Snapshot::read(after)?;
    let mut out = String::from("Snapshot comparison: before -> after (after minus before)\nRepository identity is not recorded. Use two snapshots of the same repository.\n\nApparent regular-file lengths (bytes):\n");
    let mut total = (0i128, 0i128);
    for (name, x, y) in [
        (
            "Loose objects",
            a.storage.loose_object_bytes,
            b.storage.loose_object_bytes,
        ),
        ("Pack files", a.storage.pack_bytes, b.storage.pack_bytes),
        (
            "Pack indexes",
            a.storage.pack_index_bytes,
            b.storage.pack_index_bytes,
        ),
        (
            "Temporary files",
            a.storage.temporary_bytes,
            b.storage.temporary_bytes,
        ),
        ("LFS storage", a.storage.lfs_bytes, b.storage.lfs_bytes),
        ("Reflogs", a.storage.reflog_bytes, b.storage.reflog_bytes),
        ("Other files", a.storage.other_bytes, b.storage.other_bytes),
    ] {
        row(&mut out, name, Some(x.into()), Some(y.into()));
        total.0 += i128::from(x);
        total.1 += i128::from(y);
    }
    row(
        &mut out,
        "Total apparent bytes",
        Some(total.0),
        Some(total.1),
    );
    out.push_str("\nEstimated Git object-storage bytes (overlapping ref sets; do not add rows):\n");
    let sizes: [(&str, fn(&Reachability) -> u64); 3] = [
        ("Union of enumerated refs", |r| r.union_reachable_bytes),
        ("Shared between groups", |r| r.shared_reachable_bytes),
        ("Checkpoint-only among enumerated refs", |r| {
            r.agent_exclusive_bytes
        }),
    ];
    for (name, get) in sizes {
        row(
            &mut out,
            name,
            a.git.reachability.as_ref().map(|r| get(r).into()),
            b.git.reachability.as_ref().map(|r| get(r).into()),
        );
    }
    if include_ref_targets {
        out.push_str("\nDirect ref target observations (counts; not full integrity checks):\n");
        let targets: [(&str, fn(&RefTargets) -> u64); 4] = [
            ("Checkpoint refs checked", |r| r.agent_refs_checked),
            ("Checkpoint refs with missing direct targets", |r| r.agent_missing_targets),
            ("Other refs checked", |r| r.other_refs_checked),
            ("Other refs with missing direct targets", |r| r.other_missing_targets),
        ];
        for (name, get) in targets {
            row(
                &mut out,
                name,
                a.git.ref_targets.as_ref().map(|r| get(r).into()),
                b.git.ref_targets.as_ref().map(|r| get(r).into()),
            );
        }
        out.push_str("Counts cover each snapshot's enumerated refs, not which individual refs changed or the health of descendants.\n");
    }
    out.push_str("\nThese changes do not identify a writer, allocated disk usage, or reclaimable space. Nothing was changed.\n");
    Ok(out)
}
