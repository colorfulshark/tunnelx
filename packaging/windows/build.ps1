# Compile before importing the release certificate on CI.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if ((rustc -vV) -notcontains 'host: x86_64-pc-windows-msvc') { throw 'MSVC x64 required' }
cargo build --release --locked --workspace --features tunnelx-daemon/desktop-keyring
Push-Location apps/desktop
try {
    pnpm install --frozen-lockfile
    # PowerShell consumes a bare -- when invoking the pnpm.ps1 shim.
    pnpm tauri build --ci --no-bundle --no-sign '--' --locked
} finally { Pop-Location }
