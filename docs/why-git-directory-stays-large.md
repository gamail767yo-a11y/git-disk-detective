# Why is my .git directory still large after deleting files?

Deleting a file from your working tree does not erase its contents from
earlier Git commits. A small current checkout may still have a large
object database. A repository may also contain packs, indexes, reflogs,
local LFS data or temporary files. Diagnose the storage category before
making a decision about cleanup.

This is a read-only checklist for an ordinary local Git repository. It is
not a procedure to remove data or rewrite history.

## 1. Separate working-tree size from Git data

From the root of a conventional repository with a real `.git/` directory:

```sh
git rev-parse --git-dir
du -sh .git
git count-objects -vH
```

If the first command identifies a different directory, investigate that
layout rather than assuming `.git/` contains every object. Linked worktrees
and alternate object stores need particular care.

`du` reports disk usage under the path, which can differ from apparent
file lengths. The
[Git count-objects manual](https://git-scm.com/docs/git-count-objects)
explains Git's separate loose-object counts, packed-object counts and
pack sizes. For example, a low loose-object count is compatible with a
large pack. These metrics neither enumerate files in your working tree
nor establish how much would be safe to remove.

## 2. Check which history still retains objects

On a complete local repository with Git 2.31 or later:

```sh
git rev-list --objects --all --disk-usage
git rev-list --objects --all --reflog --disk-usage
```

Run those only on a trusted local repository. Avoid traversing an incomplete
or partial clone if the operation could fetch promised objects from a
remote. The first command estimates storage for objects reachable from
the selected refs and HEAD; the second includes reflog history in the
selection. See the
[Git rev-list examples and disk-usage caveats](https://git-scm.com/docs/git-rev-list#_examples).

The difference gives a clue about retained history, not a prediction of
bytes you would recover. Git stores some objects together or relative to
others, refs can overlap, and the filesystem may account for storage
differently. Reflogs may also be useful for recovering a previous position;
see the [reflog documentation](https://git-scm.com/docs/git-reflog).

## 3. Diagnose checkpoint refs without counting shared history twice

[Git Disk Detective](../README.md) reports apparent metadata-file bytes,
Git's object counters and separate reachability estimates for ordinary
refs and refs in the exact `refs/codex/turn-diffs` namespace. It does not
infer that every large repository or temporary pack came from Codex.

The [checked-in synthetic comparison](../proof/oracle.json) illustrates
why adding the estimates for separate groups gives the wrong total:

| Estimated object storage | Example bytes |
| --- | ---: |
| Checkpoint scope | 245 |
| Other refs | 327 |
| Naive sum | 572 |
| Measured union | 529 |
| Shared by both | 43 |

The naive sum counts 43 estimated bytes twice. These are measurements in
a small disposable fixture, not a benchmark against a live user's
repository, and not reclaimable space.

To inspect your own supported repository, download the release advertised
in the [project's instructions](../README.md) or build from source:

```sh
git clone https://github.com/gamail767yo-a11y/git-disk-detective.git
cd git-disk-detective
cargo build --locked
./target/debug/git-disk-detective /absolute/path/to/your/repo --output json
```

Use a trusted conventional local repository or standalone bare repo,
preferably quiet during measurement. The tool does not support linked
worktrees, alternate object stores, partial clones, or symlinked metadata.
It does not clean, prune, repack, modify refs, or compute a guaranteed
cleanup amount.

The [JSON field reference](json-report.md) describes the units. If
`git.reachability_status` is `unavailable`, do not treat a null estimate as
zero. For example, the [missing-target proof](../proof/direct-targets.json)
contains missing direct-target evidence while its aggregate reachability
remains unavailable.

The native Git commands and the CLI's JSON report were smoke-checked on
Linux with Git 2.56.1 on a separate existing synthetic repository; both
native reachability commands reported 4,276 bytes there and the CLI
reported measured union 4,276 bytes. This repository did not have any
checkpoint-scope refs. The shared-history table above comes from the
project's distinct checked-in fixture.

## 4. Decide what needs investigation, not deletion

- If working files occupy the space, Git metadata cleanup will not solve
  that part of the problem.
- If the report shows many temporary-looking bytes, it cannot determine
  whether a Git process is actively using those files.
- If objects are shared by refs, removing a single ref may not make
  those objects unreachable.
- If retained history is the issue, review the project's recovery
  requirements and backups before considering the maintenance
  operations described in the [Git gc manual](https://git-scm.com/docs/git-gc).
  Do not run aggressive pruning while other processes may be writing.
- If the repository reports missing targets or the measurement is
  unavailable, investigate its integrity separately. A missing-target
  count is not a full integrity check.

No maintenance operation is performed by this guide or by the CLI.
Aggregated counts are redacted, but review your reports before sharing:
even file counts and storage totals can reveal private project details.

[Try the synthetic web demo](https://gamail767yo-a11y.github.io/git-disk-detective/) ·
[Project repository and build instructions](../README.md)
