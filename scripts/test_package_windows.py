"""Test archive mechanics on disposable dummy inputs, not Windows execution."""

import hashlib
from pathlib import Path
import tempfile
import unittest
import zipfile

from package_windows import ARCHIVE_NAME, BINARY_NAME, package_windows


class PackageWindowsTests(unittest.TestCase):
    revision = "1" * 40

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="gdd-package-test-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.binary = self.root / BINARY_NAME
        self.binary.write_bytes(b"dummy fixture, not an executable\x00\xff")
        (self.root / "README.md").write_bytes(b"# Synthetic README\r\n")
        (self.root / "LICENSE").write_bytes(b"Synthetic LICENSE\n")
        self.output = self.root / "dist"

    def test_exact_archive_inventory_bytes_revision_and_checksum(self):
        archive = package_windows(self.binary, self.root, self.output, self.revision)
        self.assertEqual(archive.name, ARCHIVE_NAME)
        with zipfile.ZipFile(archive) as package:
            self.assertEqual(
                sorted(package.namelist()),
                sorted([BINARY_NAME, "README.md", "LICENSE", "BUILD-REVISION.txt"]),
            )
            self.assertIsNone(package.testzip())
            for name in (BINARY_NAME, "README.md", "LICENSE"):
                self.assertEqual(package.read(name), (self.root / name).read_bytes())
            note = package.read("BUILD-REVISION.txt").decode("utf-8")
            self.assertIn("not a published release", note)
            self.assertIn(f"Git commit: {self.revision}", note)
        checksum = archive.with_suffix(".zip.sha256")
        expected = f"{hashlib.sha256(archive.read_bytes()).hexdigest()}  {ARCHIVE_NAME}\n"
        self.assertEqual(checksum.read_bytes(), expected.encode("ascii"))

    def test_existing_artifacts_are_not_overwritten(self):
        self.output.mkdir()
        archive = self.output / ARCHIVE_NAME
        archive.write_bytes(b"retain previous artifact")
        with self.assertRaises(FileExistsError):
            package_windows(self.binary, self.root, self.output, self.revision)
        self.assertEqual(archive.read_bytes(), b"retain previous artifact")

    def test_missing_input_or_invalid_revision_does_not_create_output(self):
        with self.assertRaisesRegex(ValueError, "commit SHA"):
            package_windows(self.binary, self.root, self.output, "not-a-revision")
        self.assertFalse(self.output.exists())
        (self.root / "LICENSE").unlink()
        with self.assertRaisesRegex(ValueError, "Missing package input"):
            package_windows(self.binary, self.root, self.output, self.revision)
        self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
