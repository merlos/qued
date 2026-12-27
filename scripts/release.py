#!/usr/bin/env python3
"""Validate, package, and checksum Qued release binaries."""

from __future__ import annotations

import argparse
import hashlib
from pathlib import Path
import shutil
import tarfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
PACKAGE_FILES = (
    Path("README.md"),
    Path("LICENSE"),
    Path("docs/user-guide.md"),
    Path("docs/configuration.md"),
    Path("docs/live-ai.md"),
)


def cargo_version() -> str:
    with (ROOT / "Cargo.toml").open("rb") as source:
        manifest = tomllib.load(source)
    return manifest["package"]["version"]


def validate_tag(tag: str | None) -> str:
    version = cargo_version()
    if tag is not None and tag != f"v{version}":
        raise SystemExit(
            f"release tag {tag!r} does not match Cargo.toml version v{version}"
        )
    return version


def package(target: str, archive: str, version: str, output: Path) -> Path:
    expected = cargo_version()
    if version != expected:
        raise SystemExit(f"requested version {version!r} does not match {expected!r}")
    if any(part in target for part in ("/", "\\", "..")):
        raise SystemExit("invalid target triple")

    executable = "qued.exe" if "windows" in target else "qued"
    binary = ROOT / "target" / target / "release" / executable
    if not binary.is_file():
        raise SystemExit(f"release binary not found: {binary}")
    for relative in PACKAGE_FILES:
        if not (ROOT / relative).is_file():
            raise SystemExit(f"package file not found: {relative}")

    output.mkdir(parents=True, exist_ok=True)
    stem = f"qued-v{version}-{target}"
    files = ((binary, Path(stem) / executable),) + tuple(
        (ROOT / relative, Path(stem) / relative) for relative in PACKAGE_FILES
    )
    if archive == "zip":
        destination = output / f"{stem}.zip"
        with zipfile.ZipFile(destination, "w", zipfile.ZIP_DEFLATED) as bundle:
            for source, name in files:
                bundle.write(source, name.as_posix())
    elif archive == "tar.gz":
        destination = output / f"{stem}.tar.gz"
        with tarfile.open(destination, "w:gz") as bundle:
            for source, name in files:
                bundle.add(source, arcname=name.as_posix(), recursive=False)
    else:
        raise SystemExit(f"unsupported archive type: {archive}")
    digest = hashlib.sha256(destination.read_bytes()).hexdigest()
    destination.with_name(f"{destination.name}.sha256").write_text(
        f"{digest}  {destination.name}\n", encoding="utf-8", newline="\n"
    )
    return destination


def arch_source_bundle(version: str, directory: Path, output: Path) -> Path:
    """Create a caur-compatible source bundle without executing a PKGBUILD."""
    expected = cargo_version()
    if version != expected:
        raise SystemExit(f"requested version {version!r} does not match {expected!r}")

    sources = {
        "x86_64": f"qued-v{version}-x86_64-unknown-linux-musl.tar.gz",
        "aarch64": f"qued-v{version}-aarch64-unknown-linux-musl.tar.gz",
    }
    if not directory.is_dir():
        raise SystemExit(f"release directory not found: {directory}")

    checksums = {}
    for arch, filename in sources.items():
        archive = directory / filename
        if not archive.is_file():
            raise SystemExit(f"release archive not found for {arch}: {archive}")
        checksums[arch] = hashlib.sha256(archive.read_bytes()).hexdigest()

    pkgbuild = f'''pkgname=qued
pkgver={version}
pkgrel=1
pkgdesc="Terminal Markdown and text editor with reviewable assistant edits"
arch=('x86_64' 'aarch64')
url="https://github.com/merlos/qued"
license=('MIT')
depends=('glibc')
makedepends=('rust' 'cargo')
source_x86_64=("https://github.com/merlos/qued/releases/download/v${{pkgver}}/{sources['x86_64']}")
source_aarch64=("https://github.com/merlos/qued/releases/download/v${{pkgver}}/{sources['aarch64']}")
sha256sums_x86_64=("{checksums['x86_64']}")
sha256sums_aarch64=("{checksums['aarch64']}")

package() {{
  case "$CARCH" in
    x86_64) target="x86_64-unknown-linux-musl";;
    aarch64) target="aarch64-unknown-linux-musl";;
  esac
  root="$srcdir/qued-v${{pkgver}}-$target"

  install -Dm755 "$root/qued" "$pkgdir/usr/bin/qued"
  install -Dm644 "$root/LICENSE" "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
  install -Dm644 "$root/docs/user-guide.md" "$pkgdir/usr/share/doc/$pkgname/user-guide.md"
  install -Dm644 "$root/docs/configuration.md" "$pkgdir/usr/share/doc/$pkgname/configuration.md"
  install -Dm644 "$root/docs/live-ai.md" "$pkgdir/usr/share/doc/$pkgname/live-ai.md"
}}
'''

    output.mkdir(parents=True, exist_ok=True)
    destination = output / f"qued-{version}-arch.src.tar.gz"
    staging = output / f".qued-arch-src-{version}"
    if staging.exists():
        raise SystemExit(f"staging directory already exists: {staging}")
    staging.mkdir()
    try:
        (staging / "PKGBUILD").write_text(pkgbuild, encoding="utf-8", newline="\n")
        with tarfile.open(destination, "w:gz") as bundle:
            bundle.add(staging / "PKGBUILD", arcname="PKGBUILD", recursive=False)
    finally:
        shutil.rmtree(staging)
    return destination


def checksums(directory: Path) -> Path:
    archives = sorted(
        path
        for path in directory.iterdir()
        if path.is_file() and (path.name.endswith(".tar.gz") or path.suffix == ".zip")
    )
    if not archives:
        raise SystemExit(f"no release archives found in {directory}")
    destination = directory / "SHA256SUMS"
    with destination.open("w", encoding="utf-8", newline="\n") as output:
        for archive in archives:
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            output.write(f"{digest}  {archive.name}\n")
    return destination


def main() -> None:
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="command", required=True)
    version_parser = commands.add_parser("version")
    version_parser.add_argument("--tag")
    package_parser = commands.add_parser("package")
    package_parser.add_argument("--target", required=True)
    package_parser.add_argument("--archive", choices=("tar.gz", "zip"), required=True)
    package_parser.add_argument("--version", required=True)
    package_parser.add_argument("--output", type=Path, required=True)
    checksum_parser = commands.add_parser("checksums")
    checksum_parser.add_argument("--directory", type=Path, required=True)
    arch_parser = commands.add_parser("arch-source")
    arch_parser.add_argument("--version", required=True)
    arch_parser.add_argument("--directory", type=Path, required=True)
    arch_parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()

    if args.command == "version":
        version = validate_tag(args.tag)
        print(f"RELEASE_VERSION={version}")
    elif args.command == "package":
        print(package(args.target, args.archive, args.version, args.output))
    elif args.command == "arch-source":
        print(arch_source_bundle(args.version, args.directory, args.output))
    else:
        print(checksums(args.directory))


if __name__ == "__main__":
    main()
