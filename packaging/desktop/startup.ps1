# Create or remove a login shortcut for the current account. Never requires elevation.
[CmdletBinding()]
param(
    [switch]$Remove,
    [string]$Daemon = "$env:LOCALAPPDATA\TunnelX\tunnelxd.exe"
)
$ErrorActionPreference = 'Stop'
$Path = Join-Path ([Environment]::GetFolderPath('Startup')) 'TunnelX Daemon.lnk'
if ($Remove) {
    if (Test-Path -LiteralPath $Path) { Remove-Item -LiteralPath $Path }
    return
}
$Executable = Get-Item -LiteralPath $Daemon
if ($Executable.PSIsContainer -or $Executable.Name -ne 'tunnelxd.exe') {
    throw 'Expected tunnelxd.exe'
}
$Shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($Path)
$Shortcut.TargetPath = $Executable.FullName
$Shortcut.Arguments = '--desktop'
$Shortcut.WorkingDirectory = $Executable.DirectoryName
$Shortcut.WindowStyle = 7
$Shortcut.Save()
