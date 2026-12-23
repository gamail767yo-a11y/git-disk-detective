# Compare on a disposable repository

```sh
cargo build --locked
python3 scripts/compare.py target/debug/git-disk-detective
```

Use the actual binary path if you set `CARGO_TARGET_DIR`. The script creates a new
synthetic repository and never takes an existing repository path. The app
itself remains read-only; only the comparison's test setup writes its own
fixture. The checker compares before/after file contents and modification
times, not access times (reads can update access times on some filesystems).

| Source | What is verified |
| --- | --- |
| [`git count-objects -v`](https://git-scm.com/docs/git-count-objects) | Exact matching 8 native counters, including Git's own KiB fields. |
| [`git rev-list --disk-usage --objects`](https://git-scm.com/docs/git-rev-list) | Named ordinary and checkpoint roots of known object sets and their union. The script independently verifies which objects are shared and excluded. |
| Direct file sizes | Apparent byte lengths for the fixture's known loose files, pack, index, temporary-looking file, LFS-shaped cache, reflogs, and remaining metadata. |
| [git-sizer 1.6.0](https://github.com/github/git-sizer/releases/tag/v1.6.0) (optional) | Logical, uncompressed blob count and bytes reachable from `HEAD`, checked against the known source blob contents. This is a different kind of measurement, not a metric the app claims to replace. |

To add the last comparison, install the separately published release and pass its path:

```sh
python3 scripts/compare.py target/debug/git-disk-detective --git-sizer /path/to/git-sizer
```

On Git 2.56.1, the fixture had seven loose objects, one pack with two
objects already present as loose copies, one temporary-looking file, and
one known unreferenced blob. Git selected 245 bytes from the checkpoint,
327 bytes from the ordinary ref, and 529 bytes from their union: the
43-byte difference was shared. That is not a reclaim estimate. The
packed/loose byte counts are separate apparent file observations; Git does
not guarantee [which of several copies it will use for object-size
reporting](https://git-scm.com/docs/git-cat-file#_caveats) and a repack can
change delta attribution. The fixture includes no detached HEAD or
reflog-only reachability roots. The app does not add these to its ref sets.

In the same fixture, git-sizer measured the two ordinary reachable blobs at
2,574 uncompressed bytes. That number cannot be compared as an on-disk total.
No speed benchmark, cleanup experiment, or Codex bug reproduction was run.

## Observations that motivated this scope

[Codex #67949](https://github.com/openai/codex/issues/67949) (Dec 14, 2026)
records a user's Windows checkpoint storage audit; the exact internal cause
was not independently established. [#69700](https://github.com/openai/codex/issues/69700)
(Dec 20) reports unexpected checkpoint refs and a malformed ref that blocked
pull on Linux, not a measured storage figure. The earlier
[#29388](https://github.com/openai/codex/issues/29388) (Jun 22) reports a separate
loose-object buildup. These reports do not identify what created files on
other machines and are not bugs this read-only tool fixes.

## Nearby approaches

[git-repo-doctor](https://github.com/LaughingisLaughing/git-repo-doctor) already
provides a read-only object-store inventory and additionally prints a cleanup
plan. The [experimental `codex doctor` check discussed on #54955](https://github.com/openai/codex/issues/54955)
also inventories loose objects, packs and temporary files, and counts Codex
refs. This project focuses instead on a non-actionable, redacted capture:
one explicit scope, equivalent Git counts, reachability estimates for both ref groups
and their union, and an explicit estimate of overlap. It never recommends
deleting a named file. Both related tools are mentioned for scope only; this
comparison did not run them.
