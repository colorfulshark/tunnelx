#!/usr/bin/env bash
# Optional cross-build smoke test only. Production Windows builds use package.ps1 and MSVC.
set -euo pipefail
version=$(python3 packaging/release/artifacts.py version)
out=$PWD/target/dist/windows-preview
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
triple=x86_64-pc-windows-gnu
app=apps/desktop/src-tauri/target/$triple/release
mkdir -p "$out"
cp "$app/tunnelx-gui.exe" target/$triple/release/{tunnelx,tunnelxd}.exe "$stage/"
# The GNU linker uses a dynamic WebView2 loader. Select a unique x64 build output.
mapfile -t loaders < <(find "$app/build" -path '*webview2-com-sys*/out/x64/WebView2Loader.dll')
if [[ ${#loaders[@]} != 1 ]]; then
    echo "Expected one x64 WebView2Loader.dll from webview2-com-sys" >&2
    exit 1
fi
cp "${loaders[0]}" "$stage/"
exe="$out/tunnelx-desktop-$version-windows-x86_64.exe"
makensis -DGNU_LOADER -DVERSION="$version" -DBIN="$stage" -DOUTPUT="$exe" packaging/windows/tunnelx.nsi
(cd "$out" && sha256sum "$(basename "$exe")" >"$(basename "$exe").sha256")
python3 packaging/release/artifacts.py verify --platform windows-x86_64 "$out"
