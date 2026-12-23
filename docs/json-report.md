# JSON report (schema version 1)

`--output json` emits one report. Check `schema_version` before consuming
its keys. The exit code tells you whether a report was produced, not whether
all measurements succeeded: a valid report can contain unavailable data.

## What the numbers measure

| Key | Meaning |
| --- | --- |
| `storage.file_count` | Count of regular files included in the scoped inventory. |
| `storage.*_bytes` | Apparent lengths of files in disjoint categories: `loose_object_bytes`, `pack_bytes`, `pack_index_bytes`, `temporary_bytes`, `lfs_bytes`, `reflog_bytes`, and `other_bytes`. These exclude the working tree. A sum is neither disk allocation nor a deduplicated hardlink count. |
| `git.counts` | Native [`git count-objects -v`](https://git-scm.com/docs/git-count-objects) counters. `loose_kib`, `pack_kib` and `garbage_kib` are Git's rounded KiB, not exact byte lengths; the other keys count objects, packs, packable loose copies or garbage items. A rounded zero KiB does not imply zero bytes. |
| `git.reachability` | Counts and [Git object storage estimates](https://git-scm.com/docs/git-rev-list) for the measured ref groups. These are bytes estimated in Git's current representation, not uncompressed object sizes. |
| `git.ref_targets` | Counts of enumerated refs checked and refs with a missing direct target, separately for the selected scope and for other enumerated refs. This does not check all descendant objects or validate the repository. |

`measurement` describes the units and selected namespace. `notes` and
`git.reachability_error` are human-readable explanations, not machine error codes.

The measured group totals may overlap. Use `union_reachable_bytes` for the
combined estimate and `shared_reachable_bytes` for the overlap.
`agent_exclusive_bytes` means reachable from the selected refs but not from
the other **enumerated refs**. It does not account for detached HEAD, reflogs,
the index, worktrees, or unrelated retention. Neither this estimate nor the
apparent inventory sum is a measure of reclaimable space.

For example, consider a disposable fixture with a four-byte file under
`.git/objects/info/` and a hard link to it in that same directory. The inventory
sees two regular file paths: `storage.file_count` increases by two and
`storage.other_bytes` by eight. The paths share one underlying file; eight bytes
is their combined apparent length, not an allocation or reclaimable-space
estimate.

## Unknown, zero and status

| Field | When it is null or present |
| --- | --- |
| `git.reachability_status` | `measured` if reachability totals are present; otherwise `unavailable`. |
| `git.reachability` | An object for `measured`, or `null` for `unavailable`. No partial byte estimates are published. |
| `git.reachability_error` | `null` when measured; otherwise an explanation. |
| `git.ref_targets` | `null` when the direct-target check was unavailable. A non-null count of zero means none were observed missing among the checked refs. |

For example, the [missing-target report](../proof/direct-targets.json)
counts one missing direct target among two checked refs in scope and still
reports inventory and Git counts. Its reachability totals are `null`.
The [synthetic comparison](../proof/oracle.json) shows an ordinary successful
measurement with overlapping ref groups.

## Example: read an estimate without guessing zero

Save this example as `show-estimate.py`. It reads one JSON report from stdin
and does not change the report or repository.

```python
import json
import sys

report = json.load(sys.stdin)
if report.get("schema_version") != 1:
    sys.exit("Unsupported JSON report version")

git = report["git"]
reachability = git["reachability"]
if git["reachability_status"] != "measured" or reachability is None:
    print("Agent-exclusive reachability: unavailable")
else:
    estimate = reachability["agent_exclusive_bytes"]
    print(f"Agent-exclusive reachability: {estimate} estimated object bytes")
```

From the project directory, `python3 show-estimate.py < proof/direct-targets.json`
prints `Agent-exclusive reachability: unavailable`. For a successful example,
pass it the report produced by the [disposable fixture](../fixtures/README.md).
