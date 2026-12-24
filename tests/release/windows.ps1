# Run only on a clean, disposable Windows runner.
param([Parameter(Mandatory)][string]$Installer, [switch]$Signed)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$Root = Join-Path $env:LOCALAPPDATA 'TunnelX'
$Data = Join-Path $env:APPDATA 'tunnelx'
$Startup = Join-Path ([Environment]::GetFolderPath('Startup')) 'TunnelX Daemon.lnk'
$Programs = [Environment]::GetFolderPath('Programs')
$Links = @($Startup, "$Programs\TunnelX Daemon.lnk", "$Programs\TunnelX.lnk")
$Registry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\TunnelX'
$Config = Join-Path $Data 'config.toml'
$Version = python packaging/release/artifacts.py version
if ($LASTEXITCODE) { throw 'Invalid source version' }
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Use a clean GitHub-hosted test account'
}
foreach ($Path in $Links + @($Root, $Data, $Registry)) {
    if (Test-Path -LiteralPath $Path) { throw "Existing installation at $Path" }
}
function Invoke-Setup([string]$Path, [int]$Expected = 0) {
    $Process = Start-Process -FilePath $Path -ArgumentList '/S' -Wait -PassThru
    if ($Process.ExitCode -ne $Expected) { throw "Installer exited with $($Process.ExitCode), expected $Expected" }
}
function Assert-Signature([string]$Path) {
    if (!$Signed) { return }
    $Signature = Get-AuthenticodeSignature -LiteralPath $Path
    if ($Signature.Status -ne 'Valid' -or !$Signature.TimeStamperCertificate -or
        $Signature.SignerCertificate.Thumbprint -ne $env:WINDOWS_CERT_THUMBPRINT) {
        throw "Invalid or unexpected Authenticode signature on $Path"
    }
}
function Test-Installation {
    $Info = Get-ItemProperty -LiteralPath $Registry
    if ($Info.DisplayVersion -ne $Version -or $Info.InstallLocation -ne $Root -or
        $Info.UninstallString -ne ('"' + $Root + '\Uninstall.exe"')) { throw 'Invalid install registry entry' }
    foreach ($Exe in 'tunnelxd.exe','tunnelx.exe','tunnelx-gui.exe','Uninstall.exe') {
        $File = Join-Path $Root $Exe
        if (!(Test-Path -LiteralPath $File -PathType Leaf)) { throw "Missing $Exe" }
        Assert-Signature $File
    }
    python tests/release/native.py windows-x86_64 "$Root\tunnelxd.exe" "$Root\tunnelx.exe" "$Root\tunnelx-gui.exe"
    if ($LASTEXITCODE) { throw 'Wrong executable architecture' }
    foreach ($Exe in 'tunnelxd.exe','tunnelx.exe') {
        $Actual = & "$Root\$Exe" --version
        if ($LASTEXITCODE -or !$Actual.EndsWith(" $Version")) { throw "Unexpected $Exe version" }
    }
    $Shell = New-Object -ComObject WScript.Shell
    foreach ($Path in $Links) {
        if (!(Test-Path -LiteralPath $Path)) { throw "Missing shortcut $Path" }
        $Link = $Shell.CreateShortcut($Path)
        if ($Path -eq "$Programs\TunnelX.lnk") {
            if ($Link.TargetPath -ne "$Root\tunnelx-gui.exe" -or $Link.Arguments) { throw 'Invalid GUI link' }
        } elseif ($Link.TargetPath -ne "$Root\tunnelxd.exe" -or $Link.Arguments -ne '--desktop') {
            throw "Invalid daemon shortcut $Path"
        }
    }
}
function Test-GuiLaunch([switch]$Fresh) {
    # Reproduce a clean install followed by opening only TunnelX, without logging out.
    if ($Fresh -and (Test-Path $Config)) { throw 'Unexpected existing configuration' }
    if (Get-Process tunnelxd -ErrorAction SilentlyContinue) { throw 'Unexpected running daemon' }
    $Gui = Start-Process -FilePath "$Root\tunnelx-gui.exe" -PassThru
    try {
        for ($Attempt = 0; $Attempt -lt 80; $Attempt++) {
            if ($Gui.HasExited) { throw 'GUI exited during first launch' }
            $Status = & "$Root\tunnelx.exe" --json status 2>$null
            if (!$LASTEXITCODE) { break }
            Start-Sleep -Milliseconds 250
        }
        if ($LASTEXITCODE -or !(Test-Path $Config) -or ($Status | ConvertFrom-Json).tunnels.Count -ne 0) {
            $Count = @(Get-Process tunnelxd -ErrorAction SilentlyContinue).Count
            throw "GUI-only startup failed (config present: $(Test-Path $Config), daemons: $Count, IPC exit: $LASTEXITCODE)"
        }
        $Daemons = @(Get-Process tunnelxd)
        if ($Daemons.Count -ne 1 -or $Daemons[0].Path -ne "$Root\tunnelxd.exe") {
            throw 'Expected exactly one installed user daemon'
        }
        Start-Sleep -Seconds 3
        if ($Gui.HasExited) { throw 'GUI exited while initializing the desktop' }
        $Gui.Kill()
        $Gui.WaitForExit()
        & "$Root\tunnelx.exe" --json status
        if ($LASTEXITCODE -or $Daemons[0].HasExited) { throw 'First-launch daemon died with GUI' }
        Write-Host "PASS GUI-only startup and independent daemon lifetime (fresh install: $Fresh)"
    } finally {
        if (!$Gui.HasExited) { $Gui.Kill(); $Gui.WaitForExit() }
        Get-Process tunnelxd -ErrorAction SilentlyContinue |
            Where-Object Path -eq "$Root\tunnelxd.exe" |
            ForEach-Object { $_.Kill(); $_.WaitForExit() }
    }
}
function Test-ManualStop([Diagnostics.Process]$Daemon) {
    # A manually stopped daemon must stay stopped across multiple two-second polls.
    $Gui = Start-Process -FilePath "$Root\tunnelx-gui.exe" -PassThru
    try {
        Start-Sleep -Seconds 5
        if ($Gui.HasExited -or $Daemon.HasExited -or @(Get-Process tunnelxd).Count -ne 1) {
            throw 'Opening the GUI should reuse the running daemon'
        }
        $Daemon.Kill()
        $Daemon.WaitForExit()
        Start-Sleep -Seconds 5
        if ($Gui.HasExited -or (Get-Process tunnelxd -ErrorAction SilentlyContinue)) {
            throw 'The GUI must stay open without restarting a manually stopped daemon'
        }
        Write-Host 'PASS reuse of existing daemon and no restart during background polling'
    } finally {
        if (!$Gui.HasExited) { $Gui.Kill(); $Gui.WaitForExit() }
    }
}
function Test-Startup([switch]$CheckLock) {
    $Link = (New-Object -ComObject WScript.Shell).CreateShortcut($Startup)
    $Daemon = Start-Process -FilePath $Link.TargetPath -ArgumentList $Link.Arguments -PassThru
    try {
        for ($Attempt = 0; $Attempt -lt 40; $Attempt++) {
            if ($Daemon.HasExited) { throw 'Desktop daemon exited during startup' }
            $Status = & "$Root\tunnelx.exe" --json status 2>$null
            if (!$LASTEXITCODE) { break }
            Start-Sleep -Milliseconds 250
        }
        if ($LASTEXITCODE -or !(Test-Path $Config) -or ($Status | ConvertFrom-Json).tunnels.Count -ne 0) {
            throw 'Desktop startup or default pipe failed'
        }
        if ($CheckLock) {
            Invoke-Setup $Installer 2
            & "$Root\tunnelx.exe" --json status
            if ($LASTEXITCODE) { throw 'Blocked update disrupted the daemon' }
        } else {
            Test-ManualStop $Daemon
        }
    } finally {
        if (!$Daemon.HasExited) { $Daemon.Kill(); $Daemon.WaitForExit() }
    }
}
Assert-Signature $Installer
Invoke-Setup $Installer
Test-Installation
Test-GuiLaunch -Fresh
Test-Startup -CheckLock
Add-Content $Config '# keep on upgrade' -Encoding ascii
$Hash = (Get-FileHash $Config).Hash
Invoke-Setup $Installer
Test-Installation
Test-Startup
# Repeat without a login or shortcut launch, including the existing-config case.
Test-GuiLaunch
Test-GuiLaunch
if ((Get-FileHash $Config).Hash -ne $Hash) { throw 'Configuration changed during reinstall' }
python tests/release/tunnels.py $Root --gui "$Root\tunnelx-gui.exe"
if ($LASTEXITCODE) { throw 'SSH smoke test failed' }
Invoke-Setup "$Root\Uninstall.exe"
# NSIS can finish deletion from a temporary uninstaller after the original exits.
for ($Attempt = 0; $Attempt -lt 60 -and (Test-Path -LiteralPath $Root); $Attempt++) {
    Start-Sleep -Milliseconds 250
}
foreach ($Path in $Links + @($Root, $Registry)) {
    if (Test-Path -LiteralPath $Path) { throw "Uninstall left $Path" }
}
if ((Get-FileHash $Config).Hash -ne $Hash) { throw 'Uninstall changed the configuration' }
Write-Host 'PASS NSIS, startup, named pipe, locked upgrade refusal, reinstall, uninstall and data retention'
