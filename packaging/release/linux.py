"""Build native Linux packages from locked sources, separating the two daemon variants."""
import argparse
import hashlib
import os
import platform
import re
import shutil
import struct
import subprocess
import tempfile
import urllib.request
from pathlib import Path

from artifacts import ROOT, UI, seal, version

SERVER = ROOT / "packaging/linux"
DESKTOP = ROOT / "packaging/desktop"
ARCHES = {"x86_64": "amd64", "aarch64": "arm64"}
# AppImage/type2-runtime release 20251108. Never consume the moving continuous tag.
RUNTIME = {
    "x86_64": "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d",
    "aarch64": "00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444",
}
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
GUARD = """if test -e /usr/local/lib/systemd/system/tunnelx.service; then
    echo "Uninstall the TunnelX tar installation first." >&2
    exit 1
fi
"""
RELOAD = """if test -d /run/systemd/system; then systemctl daemon-reload; fi
"""
STOP = """if test -d /run/systemd/system; then
    systemctl disable --now tunnelx.service
fi
"""
PROVISION = """umask 077
cd /usr/share/tunnelx-server
""" + (SERVER / "provision.sh").read_text() + RELOAD
DESCRIPTIONS = {"server": "TunnelX headless SSH tunnel manager",
                "desktop": "TunnelX desktop SSH tunnel manager"}


def run(*cmd, cwd=ROOT, **kwargs):
    subprocess.run(cmd, check=True, cwd=cwd, **kwargs)


def copy(src, dst, mode=0o644):
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(src, dst)
    dst.chmod(mode)


def build(edition, arch, dest):
    opts = ["cargo", "build", "--release", "--workspace", "--locked"]
    path = TARGET
    if arch != platform.machine():
        triple = f"{arch}-unknown-linux-gnu"
        opts.extend(["--target", triple])
        path /= triple
    if edition == "desktop":
        opts.extend(["--features", "tunnelx-daemon/desktop-keyring"])
    run(*opts)
    for exe in ("tunnelx", "tunnelxd"):
        copy(path / "release" / exe, dest / exe, 0o755)
    if edition == "desktop":
        run("pnpm", "install", "--frozen-lockfile", cwd=UI)
        base = TARGET if "CARGO_TARGET_DIR" in os.environ else UI / "src-tauri/target"
        run("pnpm", "tauri", "build", "--ci", "--no-bundle", "--", "--locked",
            cwd=UI, env=dict(os.environ, CARGO_TARGET_DIR=str(base)))
        copy(base / "release/tunnelx-gui", dest / "tunnelx-gui", 0o755)


def validate(binaries, edition, arch):
    """Refuse a mislabeled architecture, stale version or desktop-linked server daemon."""
    for exe in ["tunnelx", "tunnelxd"] + (["tunnelx-gui"] if edition == "desktop" else []):
        path = binaries / exe
        with path.open("rb") as f:
            header = f.read(20)
        if (header[:6] != b"\x7fELF\x02\x01" or len(header) != 20 or
                struct.unpack_from("<H", header, 18)[0] != {"x86_64": 62, "aarch64": 183}[arch]):
            raise ValueError(f"Wrong executable architecture: {path}")
        if exe == "tunnelx-gui":
            continue
        if arch == platform.machine():
            v = subprocess.check_output([path, "--version"], text=True).strip()
            package = "tunnelx-cli" if exe == "tunnelx" else "tunnelx-daemon"
            if v != f"{package} {version()}":
                raise ValueError(f"Stale binary: {v}")
        deps = subprocess.check_output(["readelf", "-d", path])
        if edition == "server" and re.search(b"lib(dbus|gtk|webkit)", deps):
            raise ValueError(f"Server contains a desktop dependency: {exe}")
        if edition == "desktop" and exe == "tunnelxd" and b"libdbus-1" not in deps:
            raise ValueError("Desktop daemon missing Secret Service support")


def stage(edition, binaries, root):
    usr = root / "usr"
    share = usr / "share"
    docs = share / "doc" / ("tunnelx-" + edition)
    copy(ROOT / "RELEASE-NOTES.md", docs / "RELEASE-NOTES.md")
    copy(ROOT / "packaging/README.md", docs / "INSTALL.md")
    for exe in ("tunnelx", "tunnelxd"):
        copy(binaries / exe, usr / "bin" / exe, 0o755)
    if edition == "server":
        for name in ("empty.toml", "example.toml"):
            copy(SERVER / name, share / "tunnelx-server" / name)
        copy(ROOT / "README.md", share / "doc/tunnelx-server/README.md")
        unit = usr / "lib/systemd/system/tunnelx.service"
        text = (SERVER / unit.name).read_text().replace("/usr/local/bin/", "/usr/bin/")
    else:
        copy(binaries / "tunnelx-gui", usr / "bin/tunnelx-gui", 0o755)
        copy(UI / "README.md", share / "doc/tunnelx-desktop/README.md")
        copy(UI / "public/OFL.txt", share / "doc/tunnelx-desktop/OFL.txt")
        copy(DESKTOP / "dev.tunnelx.desktop", share / "applications/dev.tunnelx.desktop")
        copy(UI / "src-tauri/icons/icon.png", share / "icons/hicolor/512x512/apps/dev.tunnelx.png")
        unit = usr / "lib/systemd/user/tunnelxd.service"
        text = (DESKTOP / unit.name).read_text().replace("%h/.local/bin/", "/usr/bin/")
    unit.parent.mkdir(parents=True)
    unit.write_text(text)


def deb(edition, arch, revision, root, output):
    control = root / "DEBIAN"
    control.mkdir()
    try:
        deps = ["libgcc-s1"]
        # Preserve the libc floor of the actual release runner.
        symbols = b"".join(subprocess.check_output(["readelf", "-V", path])
                           for path in (root / "usr/bin").iterdir())
        glibc = max(tuple(map(int, v.split(b"."))) for v in re.findall(rb"GLIBC_([0-9.]+)", symbols))
        deps.append("libc6 (>= " + ".".join(map(str, glibc)) + ")")
        scripts = {"preinst": GUARD}
        if edition == "server":
            deps += ["systemd", "passwd"]
            scripts.update(postinst=PROVISION, postrm=RELOAD,
                           prerm='if test "$1" = remove; then\n' + STOP + 'fi\n')
        else:
            deps += ["libdbus-1-3", "libgtk-3-0t64 | libgtk-3-0", "libwebkit2gtk-4.1-0",
                     "libayatana-appindicator3-1", "libglib2.0-0t64 | libglib2.0-0"]
        other = "desktop" if edition == "server" else "server"
        (control / "control").write_text(f"""Package: tunnelx-{edition}
Version: {version()}-{revision}
Architecture: {ARCHES[arch]}
Maintainer: TunnelX
Section: net
Priority: optional
Depends: {', '.join(deps)}
Conflicts: tunnelx-{other}
Description: {DESCRIPTIONS[edition]}
""")
        for name, script in scripts.items():
            path = control / name
            path.write_text("#!/bin/sh\nset -eu\n" + script)
            path.chmod(0o755)
        run("dpkg-deb", "--root-owner-group", "-Zxz", "-z4", "--build", root, output)
    finally:
        shutil.rmtree(control)


def rpm(edition, arch, revision, root, output):
    work = root.parent
    name = "tunnelx-" + edition
    other = "desktop" if edition == "server" else "server"
    scripts = "%pre\nset -eu\n" + GUARD
    if edition == "server":
        requires = "Requires: systemd, shadow-utils"
        scripts += ("%post\nset -eu\n" + PROVISION +
                    '%preun\nset -eu\nif test "$1" = 0; then\n' + STOP + "fi\n%postun\n" + RELOAD)
    else:
        requires = "Requires: libayatana-appindicator-gtk3"
    spec = work / (name + ".spec")
    # Both editions own only these files, never the shared /usr/bin or systemd directories.
    files = "\n".join("/" + str(p.relative_to(root)) for p in sorted(root.rglob("*")) if p.is_file())
    spec.write_text(f"""Name: {name}
Version: {version()}
Release: {revision}
Summary: {DESCRIPTIONS[edition]}
License: LicenseRef-Unspecified
Conflicts: tunnelx-{other}
{requires}

%description
{DESCRIPTIONS[edition]}

%install
cp -a "$TX_PAYLOAD/." "%{{buildroot}}/"
{scripts}
%files
%defattr(-,root,root,-)
{files}
""")
    run("rpmbuild", "-bb", "--target", arch, "--define", f"_topdir {work}",
        "--define", f"_dbpath {work}/rpmdb", "--define", "_build_id_links none", "--define", "__os_install_post %{nil}",
        spec, env=dict(os.environ, TX_PAYLOAD=str(root)))
    (result,) = (work / "RPMS").glob("*/*.rpm")
    shutil.copyfile(result, output)


def tarball(binaries, output):
    prefix = output.name.removesuffix(".tar.gz")
    run("tar", "--transform", f"s|^|{prefix}/|", "--mode=go-w", "--owner=0", "--group=0",
        "-czf", output, "README.md", "RELEASE-NOTES.md", "packaging/README.md", "-C", binaries, "tunnelx", "tunnelxd", "-C", SERVER,
        "install.sh", "uninstall.sh", "provision.sh", "empty.toml", "example.toml", "tunnelx.service")


def appimage(root, arch, output):
    """Type 2 AppImage. GTK/WebKit come from the host, just as for native packages."""
    cache = TARGET / "p3-cache" / ("runtime-" + arch)
    if not cache.exists():
        cache.parent.mkdir(parents=True, exist_ok=True)
        url = "https://github.com/AppImage/type2-runtime/releases/download/20251108/" + cache.name
        with urllib.request.urlopen(url, timeout=60) as response:
            cache.write_bytes(response.read(4 * 1024 * 1024))
    runtime = cache.read_bytes()
    if hashlib.sha256(runtime).hexdigest() != RUNTIME[arch]:
        raise ValueError(f"AppImage runtime checksum mismatch: {cache}")
    # A mounted AppImage is temporary. Never install a service pointing into its mount.
    (root / "usr/lib/systemd/user/tunnelxd.service").unlink()
    copy(DESKTOP / "AppRun", root / "AppRun", 0o755)
    copy(DESKTOP / "dev.tunnelx.desktop", root / "dev.tunnelx.desktop")
    copy(UI / "src-tauri/icons/icon.png", root / "dev.tunnelx.png")
    (root / ".DirIcon").symlink_to("dev.tunnelx.png")
    fs = root.parent / "data.squashfs"
    run("mksquashfs", root, fs, "-noappend", "-all-root", "-comp", "zstd", "-no-progress")
    with output.open("wb") as dest, fs.open("rb") as src:
        dest.write(runtime)
        shutil.copyfileobj(src, dest)
    output.chmod(0o755)


def main():
    os.umask(0o022)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("edition", choices=["server", "desktop", "all"])
    parser.add_argument("--arch", choices=ARCHES, default=platform.machine())
    parser.add_argument("--output", type=Path, default=TARGET / "dist/release")
    staging = parser.add_mutually_exclusive_group()
    staging.add_argument("--input", type=Path, help="Prebuilt staging directory with server/ and desktop/")
    staging.add_argument("--stage", type=Path, help="Retain binaries for package upgrade tests")
    parser.add_argument("--revision", type=int, default=1, help="Native package revision for upgrade tests")
    args = parser.parse_args()
    if args.arch not in ARCHES or platform.system() != "Linux" or args.revision < 1:
        parser.error("Expected Linux x86_64/aarch64 and positive revision")
    if not args.input and args.edition != "server" and args.arch != platform.machine():
        parser.error("Build Linux desktop packages on the target architecture")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    for edition in (["server", "desktop"] if args.edition == "all" else [args.edition]):
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            staging_dir = args.input or args.stage
            binaries = staging_dir.resolve() / edition if staging_dir else work / "bin"
            if not args.input:
                build(edition, args.arch, binaries)
            validate(binaries, edition, args.arch)
            root = work / "payload"
            stage(edition, binaries, root)
            prefix = f"tunnelx-{edition}-{version()}-linux-{args.arch}."
            deb(edition, args.arch, args.revision, root, work / (prefix + "deb"))
            rpm(edition, args.arch, args.revision, root, work / (prefix + "rpm"))
            if edition == "server":
                tarball(binaries, work / (prefix + "tar.gz"))
            else:
                appimage(root, args.arch, work / (prefix + "AppImage"))
            for package in work.glob(prefix + "*"):
                path = output / package.name
                shutil.copy2(package, path)
                seal(path)
                print(path, flush=True)


if __name__ == "__main__":
    main()
