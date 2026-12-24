# Exercise argument parsing through a PowerShell command like the pnpm.ps1 shim.
$ErrorActionPreference = 'Stop'
function rustc { 'host: x86_64-pc-windows-msvc' }
function cargo {
    if ($args -notcontains '--locked') { throw 'Workspace must use Cargo.lock' }
}
function pnpm {
    if ($args[0] -eq 'install') { return }
    $args -join ' '
}
$Command = & "$PSScriptRoot/../../packaging/windows/build.ps1"
if ($Command -ne 'tauri build --ci --no-bundle --no-sign -- --locked') {
    throw "Cargo argument separator lost while invoking pnpm.ps1 ($Command)"
}
Write-Output 'PASS Tauri Cargo argument forwarding'
