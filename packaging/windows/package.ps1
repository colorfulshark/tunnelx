# Build on Windows with the x86_64 MSVC toolchain. Sign only with an explicit certificate.
param([switch]$Sign)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$Version = python packaging/release/artifacts.py version
if ((rustc -vV) -notcontains 'host: x86_64-pc-windows-msvc') { throw 'MSVC x64 required' }
$Stage = (New-Item -Force -Type Directory target/windows-release).FullName
$Dist = (New-Item -Force -Type Directory target/dist/release).FullName
$Output = Join-Path $Dist "tunnelx-desktop-$Version-windows-x86_64.exe"
cargo build --release --locked --workspace --features tunnelx-daemon/desktop-keyring
Copy-Item target/release/tunnelx.exe,target/release/tunnelxd.exe $Stage
Push-Location apps/desktop
try {
    pnpm install --frozen-lockfile
    pnpm tauri build --ci --no-bundle --no-sign -- --locked
    Copy-Item src-tauri/target/release/tunnelx-gui.exe $Stage
} finally { Pop-Location }
$Nsis = "${env:ProgramFiles(x86)}\NSIS\makensis.exe"
$Options = @("/DVERSION=$Version", "/DOUTPUT=$Output", "/DBIN=$Stage")
if ($Sign) {
    $Thumbprint = $env:WINDOWS_CERT_THUMBPRINT
    if ($Thumbprint -notmatch '^[0-9a-fA-F]{40}$' -or !(Test-Path "Cert:\CurrentUser\My\$Thumbprint")) {
        throw 'Windows signing certificate unavailable'
    }
    $Tool = (Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" |
        Sort-Object FullName -Descending | Select-Object -First 1).FullName
    $Options += @("/DSIGNTOOL=$Tool", "/DTHUMBPRINT=$Thumbprint")
    function Set-ReleaseSignature([string]$Path) {
        & $Tool sign /sha1 $Thumbprint /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 $Path
        & $Tool verify /pa $Path
    }
    foreach ($Exe in 'tunnelxd.exe','tunnelx.exe','tunnelx-gui.exe') { Set-ReleaseSignature "$Stage\$Exe" }
}
& $Nsis @Options packaging/windows/tunnelx.nsi
if ($Sign) { Set-ReleaseSignature $Output }
python packaging/release/artifacts.py checksums --platform windows-x86_64 $Dist
