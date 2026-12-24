"""One release matrix shared by package builders and the publishing gate."""
import argparse
import hashlib
import json
import re
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
UI = ROOT / "apps/desktop"
TARGETS = {
    "linux-x86_64": {"server": ("tar.gz", "deb", "rpm"), "desktop": ("deb", "rpm", "AppImage")},
    "linux-aarch64": {"server": ("tar.gz", "deb", "rpm"), "desktop": ("deb", "rpm", "AppImage")},
    "windows-x86_64": {"desktop": ("exe",)},
    "macos-x86_64": {"desktop": ("app.zip", "dmg")},
    "macos-aarch64": {"desktop": ("app.zip", "dmg")},
}


def version(tag=None):
    """Reject mismatches before building or loading signing credentials."""
    core = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    versions = [
        tomllib.loads((UI / "src-tauri/Cargo.toml").read_text())["package"]["version"],
        json.loads((UI / "src-tauri/tauri.conf.json").read_text())["version"],
        json.loads((UI / "package.json").read_text())["version"],
    ]
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)", core):
        raise ValueError("Expected a stable major.minor.patch version")
    if any(item != core for item in versions) or (tag is not None and tag != "v" + core):
        raise ValueError(f"Version mismatch: expected v{core} for all components and release tag")
    if (ROOT / "RELEASE-NOTES.md").read_text(encoding="utf-8").splitlines()[0] != "# TunnelX " + core:
        raise ValueError("Update the release notes to match the package version")
    return core


def names(platform=None, edition=None):
    v = version()
    return sorted(f"tunnelx-{kind}-{v}-{target}.{ext}"
                  for target, kinds in TARGETS.items() if platform in (None, target)
                  for kind, formats in kinds.items() if edition in (None, kind)
                  for ext in formats)


def checksum(path):
    if path.is_symlink() or not path.is_file() or not path.stat().st_size:
        raise ValueError(f"Expected a nonempty regular file: {path.name}")
    with path.open("rb") as source:
        digest = hashlib.file_digest(source, "sha256").hexdigest()
    return f"{digest}  {path.name}\n".encode("ascii")


def seal(path):
    """Never replace an existing checksum at the aggregation step."""
    path.with_name(path.name + ".sha256").write_bytes(checksum(path))


def verify(folder, expected):
    allowed = set(expected) | {name + ".sha256" for name in expected}
    unexpected = {p.name for p in folder.iterdir()} ^ allowed
    if unexpected:
        raise ValueError(f"Missing or unexpected artifacts: {sorted(unexpected)}")
    lines = []
    for name in expected:
        sidecar = folder / (name + ".sha256")
        line = checksum(folder / name)
        if sidecar.is_symlink() or sidecar.read_bytes() != line:
            raise ValueError(f"SHA256 mismatch: {name}")
        lines.append(line)
    return b"".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    sub.add_parser("version").add_argument("--tag")
    for command in ("list", "checksums", "verify"):
        item = sub.add_parser(command)
        item.add_argument("--platform", choices=TARGETS)
        if command != "list":
            item.add_argument("folder", type=Path)
    sub.add_parser("manifest").add_argument("folder", type=Path)
    args = parser.parse_args()
    if args.action == "version":
        print(version(args.tag))
        return
    expected = names(getattr(args, "platform", None))
    if args.action == "list":
        print(*expected, sep="\n")
    elif args.action == "checksums":
        if {p.name for p in args.folder.iterdir()} != set(expected):
            parser.error("Generate checksums only in a clean directory with exactly the expected packages")
        for name in expected:
            seal(args.folder / name)
    else:
        content = verify(args.folder, expected)
        if args.action == "manifest":
            (args.folder / "SHA256SUMS").write_bytes(content)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        raise SystemExit(str(error)) from error
