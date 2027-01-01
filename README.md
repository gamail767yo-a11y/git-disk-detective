# Git Disk Detective

**[▶ Watch the short video walkthrough (MP4)](https://github.com/gamail767yo-a11y/git-disk-detective/releases/download/v0.2.0/git-disk-detective-narrated-v3.mp4)**

[**Try the no-install proof demo**](https://gamail767yo-a11y.github.io/git-disk-detective/) · [**Stable v0.2.1 (Linux x86-64, macOS ARM64)**](https://github.com/gamail767yo-a11y/git-disk-detective/releases/tag/v0.2.1) · [**Windows x64 (CI candidate)**](#windows-x64-candidate-artifact-or-tested-source-build)

**Find out where a Git repository is using space before changing anything.**

Git Disk Detective is a read-only Rust command-line report for an explicitly chosen local repository. It separates on-disk observations from estimates of what is reachable through Git refs, so two names pointing into the same history are not mistaken for separate copies of every object. It does not delete data, repack, prune, or change the repository.

[Worked example: Why 245 + 327 overcounts the reachable objects](docs/field-note.md)

## What this tells you that a single size number does not

The [checked-in synthetic comparison](proof/oracle.json) matched 23 independent observations from Git and direct file lengths. For the ordinary and checkpoint refs in that one disposable repository:

| Git object storage estimate | Observed bytes |
| --- | ---: |
| Checkpoint refs | 245 |
| Ordinary refs | 327 |
| Measured union (not a sum of 245 and 327) | 529 |
| Shared overlap | 43 |
| Checkpoint-only part of those ref sets | 202 |

A simple sum would double-count the measured 43-byte overlap. These are Git's object storage estimates in a synthetic object graph, **not** reclaimable bytes; results depend on Git's representation and version. In [a separate missing-target fixture](proof/direct-targets.json), one of two enumerated checkpoint refs lacked its direct target: the report showed that count while explicitly leaving reachability unavailable instead of guessing zero.

## Quickstart

**Use the [published v0.2.1 release](https://github.com/gamail767yo-a11y/git-disk-detective/releases/tag/v0.2.1) without installing Rust.** Its tested binary archives are available for Linux x86-64 (glibc 2.39 or newer) and macOS ARM64 (Apple Silicon; deployment target macOS 11.0, CI tested on macOS 26). The release is not a crates.io package.

Download the matching `.tar.gz` and its `.sha256` file to the same directory. For Linux, for example:

```sh
sha256sum -c git-disk-detective-linux-x86_64.tar.gz.sha256
tar -xzf git-disk-detective-linux-x86_64.tar.gz
./git-disk-detective /absolute/path/to/local/repo --output json
```

For Apple Silicon, use `git-disk-detective-darwin-arm64.tar.gz` and `shasum -a 256 -c git-disk-detective-darwin-arm64.tar.gz.sha256`, then extract and run the same CLI. Windows and Intel macOS are not included in this published release.

Alternatively, build from this source checkout:

```sh
git clone https://github.com/gamail767yo-a11y/git-disk-detective.git
cd git-disk-detective
cargo build --release --locked
./target/release/git-disk-detective /absolute/path/to/local/repo --output json
```

Pass a conventional local repository root or a standalone bare repo. No data is removed.

[Successful native push builds](https://github.com/gamail767yo-a11y/git-disk-detective/actions/workflows/ci.yml) can contain a native archive and SHA-256 file in the **Artifacts** section, named for the actual operating system and architecture tested in that job. These are signed-in GitHub Actions downloads with limited retention, not crates.io packages. Extract the archive and use `./git-disk-detective` with the same arguments. Verify the archive with `sha256sum -c` (Linux) or `shasum -a 256 -c` (macOS). Only successful native build jobs supply an artifact.

### Windows x64: candidate artifact or tested source build

The published v0.2.1 archives do not include Windows. The
[Windows compatibility workflow](https://github.com/gamail767yo-a11y/git-disk-detective/actions/workflows/windows.yml)
now includes candidate packaging: only a successful native Windows x64 push
run that passes the test suite, binary probe, checksum and extracted binary
probe uploads its ZIP and SHA-256 file. The ZIP contains an explicit
`BUILD-REVISION.txt` development label and commit SHA; it is not a stable
release. If no successful packaging artifact is available, use the
previously verified source-build path below.

For an available candidate, sign in to GitHub and select a successful
**main** push in the workflow above with a completed upload step. In that
run's **Artifacts**, download `git-disk-detective-Windows-X64`. Artifacts
expire after 30 days; use the source-build fallback if none is available.

First extract the downloaded outer GitHub Actions ZIP into a fresh directory.
Open PowerShell in the directory containing both
`git-disk-detective-windows-x86_64.zip` and its `.sha256` file. Install
Git for Windows and make sure `git` is on PATH. Verify the inner archive
checksum before extracting it:

```powershell
$zip = 'git-disk-detective-windows-x86_64.zip'
$actual = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
if ((Get-Content -LiteralPath "$zip.sha256" -Raw).Trim() -cne "$actual  $zip") {
    throw 'Archive checksum mismatch'
}
if (Test-Path -LiteralPath 'gdd-candidate') { throw 'Choose a fresh extraction directory' }
Expand-Archive -LiteralPath $zip -DestinationPath 'gdd-candidate'
Get-Content -LiteralPath 'gdd-candidate/BUILD-REVISION.txt'
& './gdd-candidate/git-disk-detective.exe' --version
if ($LASTEXITCODE -ne 0) { throw 'Version check failed' }
```

If you use Windows x64, you can build the source revision checked by the [native Windows CI run](https://github.com/gamail767yo-a11y/git-disk-detective/actions/runs/52732816594). This is a tested source-build path, not a downloadable Windows release or a claim about every Windows configuration.

Install Git for Windows, Rustup (with the `x86_64-pc-windows-msvc` host), and the required MSVC build tools. In a new PowerShell window, start from an ordinary writable local directory and run this block together. It creates a fresh parent directory; if that directory already exists, stop and choose another name.

```powershell
& {
    $ErrorActionPreference = 'Stop'
    if (Test-Path -LiteralPath 'gdd-windows-build') { throw 'Choose a fresh directory name' }
    $work = New-Item -ItemType Directory -Path 'gdd-windows-build' -ErrorAction Stop
    Set-Location -LiteralPath $work.FullName -ErrorAction Stop
    git clone https://github.com/gamail767yo-a11y/git-disk-detective.git
    if ($LASTEXITCODE -ne 0) { throw 'Clone failed' }
    Set-Location -LiteralPath 'git-disk-detective' -ErrorAction Stop
    $expected = 'b9c0fb5ec11f28d82d77719ece86fedb2ea831cb'
    git checkout --detach $expected
    if ($LASTEXITCODE -ne 0) { throw 'Checkout failed' }
    $actual = git rev-parse --verify HEAD
    if ($LASTEXITCODE -ne 0 -or $actual -ne $expected) { throw 'Unexpected source revision' }
    rustup toolchain install 1.100.1 --profile minimal
    if ($LASTEXITCODE -ne 0) { throw 'Toolchain installation failed' }
    cargo +1.100.1 build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
    $cli = Join-Path (Get-Location) 'target\release\git-disk-detective.exe'
    & $cli --version
    if ($LASTEXITCODE -ne 0) { throw 'Version check failed' }
    # Replace the following placeholder with a conventional local repository path.
    & $cli 'C:\path\to\local\repo' --output json
}
```

The exact revision passed 114 Rust tests on the hosted Windows x64 runner. The native executable reported `0.2.1`; a separate synthetic probe checked scans, offline snapshot comparison, and rejection of directory junctions in repository paths and Git metadata. To repeat that probe instead of scanning your own data, install Python 3 and run `python scripts/windows_probe.py target/release/git-disk-detective.exe` from the source directory. It creates and removes only its own temporary synthetic fixture.

Use an ordinary local drive path, not a linked worktree, junction, UNC path, or extended `\\?\` path. The latter was rejected during CI; network paths were not verified. Git Disk Detective neither enumerates all repositories on your drive nor repairs or reclaims storage. For an investigation of checkpoint growth, save the report and use the read-only comparison below.

## What grew between two sessions?

With the published v0.2.1 CLI or this source checkout, save two reports for the **same repository**, before and after the activity you want to compare. Keep the two files outside the repository you are measuring. Then run:

```sh
git-disk-detective /path/to/repo --output json > before.json
# Later, after your normal activity in that same repository:
git-disk-detective /path/to/repo --output json > after.json
git-disk-detective --compare before.json after.json
```

**Windows snapshot encoding:** Use PowerShell 7.4 or newer for the native-command `>` examples above (check `$LASTEXITCODE` after each capture). [Beginning in 7.4, native stdout redirection preserves the original bytes](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_redirection). Windows PowerShell 5.1 writes `>` output as [UTF-16LE](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_character_encoding). The v0.2.1 comparison reader expects UTF-8 JSON without a byte-order mark (BOM); a UTF-16 or BOM-prefixed UTF-8 snapshot is rejected, not interpreted as zero.

For an existing snapshot captured successfully in Windows PowerShell 5.1, run the following in the directory containing that report (outside the measured repository). This makes a new UTF-8 copy; it does not change the original. Choose another output name if it already exists.

```powershell
& {
    $ErrorActionPreference = 'Stop'
    $source = (Resolve-Path -LiteralPath 'before.json' -ErrorAction Stop).ProviderPath
    $destination = Join-Path (Get-Location).Path 'before-utf8.json'
    if (Test-Path -LiteralPath $destination) { throw 'Choose a new output name' }
    [System.IO.File]::WriteAllText($destination, [System.IO.File]::ReadAllText($source))
}
```

Repeat for `after.json` with a different destination such as `after-utf8.json`, then compare the two new files. Microsoft's [.NET reader](https://learn.microsoft.com/en-us/dotnet/api/system.io.file.readalltext) detects a UTF BOM and the [default text writer](https://learn.microsoft.com/en-us/dotnet/api/system.io.file.writealltext) writes UTF-8 without one. This is an encoding conversion for a completed local JSON report, not a repair or recovery of missing report data.

Try the comparison without scanning anything: `cargo run --locked -- --compare proof/snapshot-comparison/before.json proof/snapshot-comparison/after.json`.
The [actual output](proof/snapshot-comparison/result.txt) from a disposable fixture separates a 1 KiB temporary-file increase from unchanged checkpoint estimates:

```text
Temporary files: 64 -> 1088 (delta +1024)
Total apparent bytes: 1358 -> 2382 (delta +1024)
Checkpoint-only among enumerated refs: 325 -> 325 (delta 0)
```

Only the supplied JSON files are read during comparison; no Git process, repository lookup, network, or cleanup. Deltas are after minus before, not reclaimable disk space. If either reachability estimate is unavailable, its delta is `unknown`, never assumed zero. Refs can overlap, and repacking can change the estimate. The snapshots deliberately do not identify a repository, timestamp or writer: the CLI cannot tell if you supplied different repositories, reversed their order, or scanned during concurrent changes.

The command accepts the documented v1 report with matching measurement units and ref scope, as emitted by the published v0.2.0 and v0.2.1 releases and this checkout. A documented nullable field must be present, even when it is null. Use ordinary, completed files in a directory you control; neither files nor path components may be replaced while the comparison runs. This is not an atomic or hostile-filesystem reader. It rejects unrecognized shapes/fields, a static symlink or special file at the input filename, and inputs larger than 128 KiB; invalid/incompatible input exits 2 without echoing filenames or supplied text. This first version compares apparent file bytes and the union/shared/checkpoint-only reachability estimates. It does not compare Git's rounded KiB counters.

The default output remains unchanged; on the development branch, append `--include-ref-targets` to
compare the counts of enumerated checkpoint and other refs checked and their
missing direct targets:

```sh
cargo run --locked -- --compare /path/to/before.json /path/to/after.json --include-ref-targets
```

This opt-in flag is not in the published v0.2.1 binary. A direct-target count
can change even when apparent bytes remain unchanged and reachability
becomes unavailable (see the motivation in [Codex #69700](https://github.com/openai/codex/issues/69700)).
Null checks remain unknown, never zero. These are aggregate counts, not
evidence of which ref changed, what caused it, or whether the repository is
healthy; the command still reads only the two supplied snapshots and
performs no repair or cleanup.

## Build and try the synthetic demo

Use Git with `rev-list --disk-usage` support
([introduced in Git 2.31](https://github.com/git/git/blob/master/Documentation/RelNotes/2.31.0.adoc))
and Rust/Cargo. This source checkout pins Rust 1.100.1 via Rustup; the crate
declares a minimum Rust version of 1.85.

From the extracted source folder:

```sh
cargo build --locked
demo_root=$(mktemp -d "${TMPDIR:-/tmp}/git-disk-detective.XXXXXX")
demo_root=$(cd "$demo_root" && pwd -P)
repo=$(sh fixtures/build.sh "$demo_root/case")
cargo run --locked -- "$repo"
cargo run --locked -- "$repo" --output html > "$demo_root/report.html"
```

Open the HTML report locally. The fixture creates a disposable repository
on purpose, with invented commits, refs and temporary-looking files. It does
not reproduce a Codex bug or touch your existing repositories. The
`cargo run` command itself reads the repository; the shell redirection writes
the report beside it.

To install the binary from this source package:

```sh
cargo install --path . --locked
git-disk-detective /absolute/path/to/local/repo --output json
```

This command installs from the checked-out source tree. By default Cargo puts
the binary under `$HOME/.cargo/bin`; add that directory to your PATH if
needed. Without installation, use
`cargo run --locked -- /absolute/path/to/local/repo --output json`.

Choose a conventional repository root with a real `.git/` directory or a
standalone bare repository. This release does not support `.git` pointer
files or linked worktrees, alternate object stores, partial/promisor clones,
or symlinks in the repository path or its metadata. Use a physical path (`pwd -P`) if needed. It does not scan global app caches or your
home directory as a general filesystem tree. A repository is not locked
for an atomic snapshot; prefer a quiet one if totals need to be repeatable.

**Output:** text by default, plus `--output json` and `--output html`.
See the [version 1 JSON field reference](docs/json-report.md) for units, nullable
measurements, and an example for scripted consumers.
Exit **0** means a report was produced, even if reachability is marked
unavailable. Exit **2** means invalid input, unsupported repository scope
or a scan/setup failure.

## Read the report

| Measurement | How to interpret it |
| --- | --- |
| Git object counts and KiB | Git's own `count-objects -v` values, including its aggregate size fields. |
| Apparent file bytes | File lengths of scoped metadata categories at scan time, not allocated disk blocks or deduplicated hardlinks. |
| Reachable object bytes | Git's storage estimate for objects reachable from selected refs, not filesystem totals or uncompressed object contents. |

Refs in the exact `refs/codex/turn-diffs` namespace and under it form the
checkpoint group. All other enumerated refs form the ordinary group. Git
measures the reachable groups and their union. Identical starting object IDs or
literal containment between the two starting sets allow an exact measurement to be reused. The shared and checkpoint-only figures are derived from those overlapping sets. This is a
comparison of the enumerated refs only: detached HEAD, reflogs, worktree
state and the index are not extra reachability roots. Reflog files may still
appear in the filesystem categories.


- A repository's measured storage and the estimated bytes of objects reachable from a ref group are different quantities. Use the measured union rather than adding the checkpoint and ordinary reachability totals.
- The temporary category uses filename patterns such as `tmp_pack_*` under the object directory. It reports aggregate apparent lengths at scan time, not file age, which process wrote a file, or whether cleanup is safe. It does not check live activity.
- Changing a ref does not necessarily release disk space. Git may keep data through another ref, a reflog, a worktree, pack data or other retention. Filesystem allocation can also differ from apparent file size. This report does not calculate a guaranteed reclaimable amount.
- Temporary data may change while an app or Git is busy. Compare measurements only after noting the repository, time and storage scope of each scan. Reports omit raw repository paths, ref names and object IDs. Review even an aggregated report before sharing; counts and byte totals can still describe a private workspace.

## Why this exists

In a [December 14, 2026 Codex issue](https://github.com/openai/codex/issues/67949), a Windows user reported Git-object growth associated with desktop turn-diff checkpoints. A [December 10, 2026 comment on a separate report](https://github.com/openai/codex/issues/54955) described new temporary packs accumulating on a Mac. Those are individual reports, not claims that all versions, operating systems or repositories are affected. The tool reports storage evidence and does not diagnose or fix Codex.

For a direct Git summary, [`git count-objects -v`](https://git-scm.com/docs/git-count-objects) reports loose objects, packs and garbage. [`git rev-list --objects`](https://git-scm.com/docs/git-rev-list) provides object reachability from selected revisions. [git-sizer](https://github.com/github/git-sizer) is a broader repository-shape and size checker. Git Disk Detective collects its scoped storage/ref observations in one report; it does not replace those tools or claim parity with everything they measure.

Run `cargo test --locked` for the synthetic tests. The [comparison notes](docs/comparison.md) explain which metrics were checked against Git and which were not compared.

[MIT License](LICENSE).

## Direct ref targets (v0.2.0)

The JSON `git.ref_targets` object and the human reports separately count
enumerated checkpoint-scope refs and other refs whose **direct target
object Git reports missing**. Multiple refs to one missing object count
individually. Metadata comes from bounded `git cat-file --batch-check`
with local transports disabled; object payloads, OIDs, and reference
names are not in reports. A null result means the check was unavailable,
not that targets were healthy.

A missing direct target keeps the aggregate reachability bytes unavailable;
the file inventory and Git counts remain independently visible. Zero
missing direct targets is **not** a repository integrity verdict: it
does not cover refs Git omits, invalid ref syntax, corrupt/absent descendants,
reflog roots, remote-side objects, or concurrent changes. No repair, fetch,
delete, clean, prune, or GC operation is provided.

Motivating reports: [Codex #69700, Dec 20 2026](https://github.com/openai/codex/issues/69700)
describes a checkpoint with a bad object and a failed fetch; the local
synthetic regression checks direct target evidence, not the upstream
fetch failure or its cause. [Codex #67949, Dec 14 2026](https://github.com/openai/codex/issues/67949)
describes checkpoint object growth. Tests only use disposable synthetic
repositories. To verify the scoped behavior run
`cargo test --locked --test ref_targets`.
