use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Apparent lengths of ordinary file pathnames inside the selected Git metadata.
/// The classes are disjoint; this is not block allocation or hardlink deduplication.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Storage {
    pub loose_object_bytes: u64,
    pub pack_bytes: u64,
    pub pack_index_bytes: u64,
    pub temporary_bytes: u64,
    pub lfs_bytes: u64,
    pub reflog_bytes: u64,
    pub other_bytes: u64,
    pub file_count: u64,
}

/// Values reported by Git count-objects -v; size units are Git's KiB.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitCounts {
    pub loose_count: u64,
    pub loose_kib: u64,
    pub in_pack: u64,
    pub packs: u64,
    pub pack_kib: u64,
    pub prune_packable: u64,
    pub garbage_count: u64,
    pub garbage_kib: u64,
}

/// Estimates for the selected ref roots only. No field means reclaimable space.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reachability {
    pub agent_ref_count: u64,
    pub other_ref_count: u64,
    pub agent_reachable_bytes: u64,
    pub other_reachable_bytes: u64,
    pub union_reachable_bytes: u64,
    pub shared_reachable_bytes: u64,
    pub agent_exclusive_bytes: u64,
}

/// Direct targets of refs enumerated by Git, not a full object integrity check.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefTargets {
    pub agent_refs_checked: u64,
    pub other_refs_checked: u64,
    pub agent_missing_targets: u64,
    pub other_missing_targets: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collection {
    pub counts: GitCounts,
    pub reachability: Option<Reachability>,
    pub ref_targets: Option<RefTargets>,
    pub reachability_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub schema_version: u32,
    pub storage: Storage,
    pub git: Collection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    pub git_dir: PathBuf,
    pub storage: Storage,
}
