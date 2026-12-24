"""Native Windows compatibility probe using only test-owned synthetic Git data."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def run(args, **kwargs):
    return subprocess.run(args, check=True, capture_output=True, **kwargs)


def git(repo, *args):
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
               GIT_TERMINAL_PROMPT="0", GIT_AUTHOR_NAME="Synthetic Fixture",
               GIT_AUTHOR_EMAIL="fixture@example.invalid",
               GIT_COMMITTER_NAME="Synthetic Fixture",
               GIT_COMMITTER_EMAIL="fixture@example.invalid")
    return run(["git", "-C", str(repo), "-c", "core.autocrlf=false",
                "-c", "commit.gpgSign=false", "-c", "core.hooksPath=" + str(repo / "empty-hooks"),
                *args], env=env)


def create_junction(alias, target):
    if os.name == "nt":
        run(["cmd.exe", "/d", "/c", "mklink", "/J", str(alias), str(target)])
    else:
        alias.symlink_to(target, target_is_directory=True)


def remove_alias(alias):
    if os.name == "nt":
        os.rmdir(alias)
    else:
        alias.unlink()


binary = str(Path(sys.argv[1]).resolve(strict=True))
print(run([binary, "--version"]).stdout.decode().strip())
with tempfile.TemporaryDirectory(prefix="windows-probe-") as temp:
    root = Path(temp)
    repo = root / "fixture repo"
    repo.mkdir()
    (repo / "empty-hooks").mkdir()
    git(repo, "init", "--quiet", "--initial-branch=baseline", "--object-format=sha1")
    (repo / "sample.txt").write_bytes(b"first synthetic file\n")
    git(repo, "add", "sample.txt")
    git(repo, "commit", "--quiet", "-m", "synthetic baseline")

    def scan(path):
        return subprocess.run([binary, str(path), "--output", "json"], capture_output=True)

    before = scan(repo)
    assert before.returncode == 0, before.stderr
    report = json.loads(before.stdout)
    assert report["schema_version"] == 1
    assert report["measurement"]["cleanup_performed"] is False
    assert report["storage"]["file_count"] > 0
    assert report["git"]["reachability_status"] == "measured"

    # Check the same synthetic repo via both path forms. If Git does not accept
    # the verbatim namespace, it must fail closed rather than emit a report.
    if os.name == "nt":
        extended_path = "\\\\?\\" + str(repo)
        extended = scan(Path(extended_path))
        if extended.returncode == 0:
            assert json.loads(extended.stdout) == report
            print("Verbatim local path also matches ordinary path")
        else:
            assert extended.returncode == 2 and not extended.stdout
            print("Verbatim local path not supported; ordinary path remains tested")

    (repo / "sample.txt").write_bytes(b"second synthetic file\n")
    git(repo, "add", "sample.txt")
    git(repo, "commit", "--quiet", "-m", "synthetic change")
    after = scan(repo)
    assert after.returncode == 0, after.stderr
    assert json.loads(after.stdout)["git"]["reachability_status"] == "measured"
    a, b = root / "before.json", root / "after.json"
    a.write_bytes(before.stdout)
    b.write_bytes(after.stdout)
    assert run([binary, "--compare", str(a), str(b)]).stdout

    alias = root / "alias"
    create_junction(alias, repo)
    try:
        rejected = scan(alias)
        assert rejected.returncode != 0, "Accepted a linked repository root"
    finally:
        remove_alias(alias)

    # An unexpected linked directory within .git must not allow the scanner
    # to walk metadata outside the selected repository.
    outside = root / "outside"
    outside.mkdir()
    sentinel = outside / "do-not-read.txt"
    sentinel.write_bytes(b"synthetic sentinel")
    link = repo / ".git" / "test-junction"
    create_junction(link, outside)
    try:
        rejected = scan(repo)
        assert rejected.returncode != 0, "Accepted linked Git metadata"
    finally:
        remove_alias(link)
    assert sentinel.read_bytes() == b"synthetic sentinel"
    print("Native Git scan, offline snapshot compare and linked-path rejection passed")
