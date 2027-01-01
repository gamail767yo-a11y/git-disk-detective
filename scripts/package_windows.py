"""Build a checksum-verified Windows candidate archive from an already built CLI."""

import argparse
import hashlib
from pathlib import Path
import re
import zipfile


ARCHIVE_NAME = "git-disk-detective-windows-x86_64.zip"
BINARY_NAME = "git-disk-detective.exe"


def sha256(path: Path) -> str:
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def package_windows(binary: Path, repo: Path, output: Path, revision: str) -> Path:
    if not re.fullmatch(r"[0-9a-f]{40}", revision):
        raise ValueError("Expected the exact 40-character Git commit SHA")
    if binary.name != BINARY_NAME:
        raise ValueError(f"Expected a built {BINARY_NAME}")

    sources = {
        BINARY_NAME: binary,
        "README.md": repo / "README.md",
        "LICENSE": repo / "LICENSE",
    }
    for source in sources.values():
        if not source.is_file():
            raise ValueError(f"Missing package input: {source.name}")

    # Only package into a fresh directory; never replace an earlier artifact.
    output.mkdir(parents=True, exist_ok=False)
    archive = output / ARCHIVE_NAME
    revision_note = (
        f"Development CI candidate (not a published release)\nGit commit: {revision}\n"
    )
    with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED) as package:
        for name, source in sources.items():
            package.write(source, arcname=name)
        package.writestr("BUILD-REVISION.txt", revision_note)

    # Read the final archive and compare every member with its own input.
    with zipfile.ZipFile(archive) as package:
        if package.testzip() is not None:
            raise ValueError("Windows package CRC verification failed")
        if sorted(package.namelist()) != sorted([*sources, "BUILD-REVISION.txt"]):
            raise ValueError("Unexpected Windows package inventory")
        for name, source in sources.items():
            if package.read(name) != source.read_bytes():
                raise ValueError(f"Windows package changed {name}")
        if package.read("BUILD-REVISION.txt") != revision_note.encode("utf-8"):
            raise ValueError("Windows package revision verification failed")

    checksum = archive.with_suffix(archive.suffix + ".sha256")
    with checksum.open("x", encoding="ascii", newline="\n") as receipt:
        receipt.write(f"{sha256(archive)}  {ARCHIVE_NAME}\n")
    return archive


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("revision")
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    archive = package_windows(args.binary, repo, args.output, args.revision)
    print(f"Verified archive: {archive.name}")


if __name__ == "__main__":
    main()
