# Run only on a clean, disposable Windows runner.
param([Parameter(Mandatory)][string]$Installer, [switch]$Signed)
$ErrorActionPreference = 'Stop'
$Root = Join-Path $env:LOCALAPPDATA 'TunnelX'
$Data = Join-Path $env:APPDATA 'tunnelx'
$Startup = Join-Path ([Environment]::GetFolderPath('Startup')) 'TunnelX Daemon.lnk'
if ($env:GITHUB_ACTIONS -ne 'true' -or (Test-Path $Root) -or (Test-Path $Data) -or (Test-Path $Startup)) {
    throw 'Use a clean GitHub-hosted test account'
}
function Invoke-Setup([string]$Path) {
    $Process = Start-Process -FilePath $Path -ArgumentList '/S' -Wait -PassThru
    if ($Process.ExitCode -ne 0) { throw "Installer exited with $($Process.ExitCode)" }
}
Invoke-Setup $Installer
foreach ($Exe in 'tunnelxd.exe','tunnelx.exe','tunnelx-gui.exe','Uninstall.exe') {
    $File = Join-Path $Root $Exe
    if (!(Test-Path $File)) { throw "Missing $Exe" }
    if ($Signed -and (Get-AuthenticodeSignature $File).Status -ne 'Valid') { throw "Invalid signature on $Exe" }
}
if (!(Test-Path $Startup)) { throw 'Missing user startup shortcut' }
New-Item -Type Directory $Data | Out-Null
$Config = Join-Path $Data 'config.toml'
Set-Content $Config '# keep on upgrade' -Encoding ascii
$Hash = (Get-FileHash $Config).Hash
Invoke-Setup $Installer
python tests/release/tunnels.py $Root
if ($LASTEXITCODE) { throw 'SSH smoke test failed' }
Invoke-Setup "$Root\Uninstall.exe"
if ((Test-Path "$Root\tunnelxd.exe") -or (Test-Path $Startup) -or (Get-FileHash $Config).Hash -ne $Hash) {
    throw 'Removal or configuration preservation failed'
}
