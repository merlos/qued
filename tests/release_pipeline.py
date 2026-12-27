#!/usr/bin/env python3
"""Tests for the cross-platform release packaging helper."""

import importlib.util
from pathlib import Path
import tarfile
import tempfile
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("qued_release", ROOT / "scripts/release.py")
release = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(release)


class ReleasePipelineTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="qued-release-")
        self.addCleanup(self.temporary.cleanup)
        self.original_root = release.ROOT
        release.ROOT = Path(self.temporary.name)
        self.addCleanup(setattr, release, "ROOT", self.original_root)
        (release.ROOT / "docs").mkdir()
        (release.ROOT / "Cargo.toml").write_text(
            '[package]\nname = "qued"\nversion = "1.2.3"\n', encoding="utf-8"
        )
        for relative in release.PACKAGE_FILES:
            path = release.ROOT / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(str(relative), encoding="utf-8")

    def binary(self, target, executable):
        path = release.ROOT / "target" / target / "release" / executable
        path.parent.mkdir(parents=True)
        path.write_bytes(b"binary")

    def test_tag_must_match_manifest(self):
        self.assertEqual(release.validate_tag("v1.2.3"), "1.2.3")
        with self.assertRaises(SystemExit):
            release.validate_tag("v1.2.4")

    def test_packages_unix_archive_with_single_root(self):
        target = "x86_64-unknown-linux-musl"
        self.binary(target, "qued")
        archive = release.package(target, "tar.gz", "1.2.3", release.ROOT / "dist")
        with tarfile.open(archive) as bundle:
            names = bundle.getnames()
        self.assertIn(f"qued-v1.2.3-{target}/qued", names)
        self.assertIn(f"qued-v1.2.3-{target}/LICENSE", names)

    def test_packages_arm64_unix_archive_with_single_root(self):
        target = "aarch64-unknown-linux-musl"
        self.binary(target, "qued")
        archive = release.package(target, "tar.gz", "1.2.3", release.ROOT / "dist")
        with tarfile.open(archive) as bundle:
            names = bundle.getnames()
        self.assertIn(f"qued-v1.2.3-{target}/qued", names)
        self.assertIn(f"qued-v1.2.3-{target}/LICENSE", names)

    def test_generates_dual_arch_caur_source_bundle(self):
        dist = release.ROOT / "dist"
        dist.mkdir()
        for target in ("x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl"):
            archive = dist / f"qued-v1.2.3-{target}.tar.gz"
            archive.write_bytes(f"{target}-binary".encode())

        bundle = release.arch_source_bundle("1.2.3", dist, dist)
        with tarfile.open(bundle) as archive:
            self.assertEqual(archive.getnames(), ["PKGBUILD"])
            pkgbuild = archive.extractfile("PKGBUILD").read().decode("utf-8")

        self.assertIn("pkgname=qued", pkgbuild)
        self.assertIn("pkgver=1.2.3", pkgbuild)
        self.assertIn("pkgrel=1", pkgbuild)
        self.assertIn("arch=('x86_64' 'aarch64')", pkgbuild)
        self.assertIn("source_x86_64=(\"https://github.com/merlos/qued/releases/download/v${pkgver}/qued-v1.2.3-x86_64-unknown-linux-musl.tar.gz\")", pkgbuild)
        self.assertIn("source_aarch64=(\"https://github.com/merlos/qued/releases/download/v${pkgver}/qued-v1.2.3-aarch64-unknown-linux-musl.tar.gz\")", pkgbuild)
        self.assertIn("sha256sums_x86_64=(", pkgbuild)
        self.assertIn("sha256sums_aarch64=(", pkgbuild)
        self.assertNotIn("SKIP", pkgbuild)

    def test_arch_source_bundle_requires_both_linux_archives(self):
        dist = release.ROOT / "dist"
        dist.mkdir()
        (dist / "qued-v1.2.3-x86_64-unknown-linux-musl.tar.gz").write_bytes(b"x86")
        with self.assertRaises(SystemExit):
            release.arch_source_bundle("1.2.3", dist, dist)

    def test_packages_windows_and_generates_checksums(self):
        target = "x86_64-pc-windows-msvc"
        self.binary(target, "qued.exe")
        archive = release.package(target, "zip", "1.2.3", release.ROOT / "dist")
        with zipfile.ZipFile(archive) as bundle:
            self.assertIn(f"qued-v1.2.3-{target}/qued.exe", bundle.namelist())
        sidecar = archive.with_name(f"{archive.name}.sha256")
        self.assertRegex(
            sidecar.read_text(encoding="utf-8"),
            rf"^[0-9a-f]{{64}}  {archive.name}\n$",
        )
        checksum = release.checksums(release.ROOT / "dist").read_text(encoding="utf-8")
        self.assertRegex(checksum, rf"^[0-9a-f]{{64}}  {archive.name}\n$")


if __name__ == "__main__":
    unittest.main()
