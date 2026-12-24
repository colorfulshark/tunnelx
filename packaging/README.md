# TunnelX 构建与发布

## 发布约定

工作区的 `Cargo.toml`、桌面 `Cargo.toml`、`tauri.conf.json` 和 `package.json` 使用同一版本。调整版本时同步更新两个 Cargo.lock 和根目录的 RELEASE-NOTES.md。正式标签格式为 `v主版本.次版本.修订版本`。不要为重复构建覆盖已有标签或已发布的文件。

`python3 packaging/release/artifacts.py list` 输出当前版本的 17 个文件名。每份安装包单独附带 SHA256。全平台汇总时会核对文件名、数量、实际文件内容和构建端生成的校验文件。多余文件、空文件、符号链接、缺包、旧版本和校验值不匹配都会导致失败。工作目录应保持干净，复用之前的输出时请先将旧版本移至其他目录。

| 平台 | 正式构建环境 | 产物 |
| --- | --- | --- |
| Linux x86_64 / ARM64 | 对应架构的 Ubuntu 24.04 | 每个架构有服务端 tar.gz、DEB、RPM 和桌面 DEB、RPM、AppImage |
| Windows x64 | Windows MSVC、WebView2、NASM、NSIS 3 | 当前用户 EXE 安装程序 |
| macOS Intel / Apple Silicon | 对应架构的 macOS、Xcode 命令行工具 | 包含 APP 的 ZIP 和 DMG |

## 安装、升级和卸载

优先安装与架构匹配的系统包。在安装前按文末步骤验证来源。服务端和桌面端会提供同名程序，两个原生包互斥。从旧 tar 安装切换到原生包前，运行旧目录的 `sudo ./uninstall.sh`，确认配置和凭据仍在，再安装新包。不要把桌面用户服务当成系统服务来运行。

### Linux Server

以下示例使用 0.3.0 和本机架构。选择一种包管理器。

```sh
sudo apt install "./tunnelx-server-0.3.0-linux-$(uname -m).deb"
sudo dnf install "./tunnelx-server-0.3.0-linux-$(uname -m).rpm"
```

原生包使用 `/usr/bin` 和 `/usr/lib/systemd/system/tunnelx.service`，示例位于 `/usr/share/tunnelx-server/example.toml`。首次安装创建独立的低权限账户和 `/etc/tunnelx/config.toml`，默认不启动服务。按[服务端配置说明](../README.md)准备凭据，使用原生包时把示例里的 `/usr/local/bin` 替换为 `/usr/bin`。

```sh
sudo -u tunnelx /usr/bin/tunnelx config validate
sudo systemctl enable --now tunnelx.service
sudo -u tunnelx /usr/bin/tunnelx --socket /run/tunnelx/control.sock status
```

升级用相同安装命令指定新版本文件，确认后执行 `sudo systemctl restart tunnelx.service`。卸载使用 `sudo apt remove tunnelx-server` 或 `sudo dnf remove tunnelx-server`。卸载会停止系统服务，保留账户、配置、凭据、覆盖文件和状态目录。tar.gz 解压后运行 `sudo ./install.sh`，更新时重复安装，卸载运行 `sudo ./uninstall.sh`。tar 方式使用 `/usr/local/bin`。

### Linux Desktop

将上面的文件名换成 `tunnelx-desktop` 安装后，用普通用户运行以下命令。

```sh
systemctl --user daemon-reload
systemctl --user enable --now tunnelxd.service
tunnelx-gui
```

原生包使用 `/usr/lib/systemd/user/tunnelxd.service`。若之前安装了 `~/.config/systemd/user/tunnelxd.service`，先核对其内容并移走旧覆盖文件。升级前退出界面并执行 `systemctl --user stop tunnelxd.service`，升级后重新加载用户单元、启动服务。卸载前执行 `systemctl --user disable --now tunnelxd.service`，再用包管理器移除 `tunnelx-desktop`。对每个启用过的用户分别操作。

AppImage 可独立存放。为减小分发体积，使用系统的 WebKitGTK 4.1、GTK 3、D-Bus、Ayatana AppIndicator 和已解锁的 Secret Service。AppImage 挂载需 FUSE，无法挂载时可在独立目录中执行 `--appimage-extract`，改用解出的 `squashfs-root/AppRun`。以下命令分别在不同终端运行，路径按实际文件调整。

```sh
chmod +x ./TunnelX.AppImage
./TunnelX.AppImage --daemon
./TunnelX.AppImage
./TunnelX.AppImage --cli status
```

升级时退出界面并终止前台 Daemon 后替换文件。删除 AppImage 或解包目录即可卸载。不要把动态挂载目录写进永久服务单元。

### Windows

需要 Microsoft Edge WebView2 Runtime。运行当前用户安装程序，安装位置为 `%LOCALAPPDATA%\TunnelX`。安装程序为当前用户创建开始菜单项、登录启动快捷方式和卸载项。安装后直接打开 TunnelX 即可。首次打开或点击“重新连接”时，安装版会在默认命名管道不存在时启动同目录的后台程序。指定了 `TUNNELX_SOCKET` 时，请自行启动对应的服务。定时刷新不会重启已停止的后台程序。

若仍未连接，请在开始菜单打开 TunnelX Daemon，或在 PowerShell 中运行以下命令查看启动错误。若后台程序已经运行，只需执行第二条命令检查连接。

```powershell
& "$env:LOCALAPPDATA\TunnelX\tunnelxd.exe" --desktop
# 在另一个 PowerShell 窗口检查后台状态
& "$env:LOCALAPPDATA\TunnelX\tunnelx.exe" --json status
```

升级前选择“退出界面”，终止当前用户的 tunnelxd，运行新安装程序。通过系统“已安装的应用”卸载。安装程序不会主动终止隧道进程，也不会删除 `%APPDATA%\tunnelx` 或凭据管理器中的数据。

### macOS

将 APP 从 DMG 或 ZIP 复制到固定位置，以当前登录用户执行以下命令。

```sh
/Applications/TunnelX.app/Contents/Resources/manage-daemon.sh install
/Applications/TunnelX.app/Contents/MacOS/tunnelx status
```

升级和卸载前先退出 GUI，再执行 `/Applications/TunnelX.app/Contents/Resources/manage-daemon.sh uninstall`。替换应用后再次执行 `install`，或直接移除应用完成卸载。脚本只管理当前用户的 `dev.tunnelx.daemon` LaunchAgent。

## 从源码构建

需要 Rust stable、C/C++ 工具链、Python 3.11 以上版本和 Make。桌面端还需[桌面构建依赖](../apps/desktop/README.md)。Linux 完整打包另外需要 `dpkg-deb`、`rpmbuild`、`readelf` 和 `mksquashfs`。首次创建 AppImage 时下载 [Type 2 runtime 20251108](https://github.com/AppImage/type2-runtime/releases/tag/20251108)，按架构验证固定的 SHA256。离线时可预置到 `target/p3-cache/runtime-x86_64` 或 `runtime-aarch64`。

```sh
make release-check
make release-server
make release-desktop
make release-linux
make release-linux-test
```

单独的服务端和桌面包分别位于 `target/dist/server-<arch>` 和 `target/dist/desktop-<arch>`。全套原生构建写入 `target/dist/release`。保留的 `make package` 仍生成旧命名的 x86_64 服务端 tar.gz。配置好 Rust target、交叉 C 工具链和链接器后，可用 `make release-server ARCH=aarch64`。仅在同一主机架构构建正式桌面包。用于复测的 `--input` 接受已编译的 `server/`、`desktop/` 目录。

Windows GNU 交叉构建仅用于预览。准备好 `x86_64-pc-windows-gnu` release 版的三个程序后，可在 Linux 上执行 `packaging/windows/preview.sh`。它从当前构建目录选择 x64 WebView2Loader.dll，输出未签名安装程序到 `target/dist/windows-preview`。请勿将该目录混入正式发行资产。

Windows 在 PowerShell 7 中运行 `./packaging/windows/package.ps1`。macOS 运行 `packaging/macos/package.sh`。测试依赖使用独立虚拟环境安装 `python -m pip install -r tests/release/requirements.txt`。Intel Mac 需要先按下节编译测试依赖。AsyncSSH 只在测试时启用本机回环服务器。产品没有 Python 或系统 SSH 客户端依赖。

- `make release-check` 运行发布清单测试，使用临时 GPG 密钥做签名和篡改检测。
- `make release-linux-test` 需要 Docker、rpm2cpio 和 cpio，在 Debian 和 Fedora 容器内验证两种原生包的安装、修订版本 1 至 2 的升级和卸载。容器测试不修改宿主机的软件包。
- `TX_NATIVE_PACKAGES=target/dist/release TX_NATIVE_UPGRADE=target/release-upgrade tests/systemd/run.sh` 需要 x86_64 KVM，在隔离虚拟机内验证加密凭据、服务恢复、tar 安装和 DEB 升级。
- `python tests/release/tunnels.py <二进制目录> --cycles 20` 使用并发四种隧道反复传输、关闭并恢复，Linux 额外检查文件描述符数量。
- 加上 `--gui <已安装 GUI 的路径>`，会在四个监听端口就绪后启动 GUI，强制退出 GUI，再通过同一个 Daemon 检查状态和实际传输。请使用独立测试账户以免影响正在使用的 GUI。

## Windows 和 macOS 原生验收

使用 [Native desktop installation](../.github/workflows/native-install.yml) 单独验证 Windows x64 MSVC、macOS Intel 和 Apple Silicon。推送到 `ci/native-*` 分支会自动运行。工作流进入默认分支后也可以从 Actions 手动运行。任务只读仓库，使用临时账户，不访问签名环境。三项任务分别上传包含提交号的测试包和 SHA256，保留 14 天。macOS 使用临时本地签名，Windows 未签名。

Intel Mac 上的 CPython 3.13 没有本项目锁定的 cryptography 51.0.1 预编译包。测试机需要 Rust、Xcode 命令行工具和 Homebrew OpenSSL 3。在 Python 虚拟环境中运行以下命令，第一步校验源码包的 SHA256，第二步只安装剩余依赖的预编译包。

```sh
export OPENSSL_DIR="$(brew --prefix openssl@3)"
python -m pip install --require-hashes --no-deps --no-binary=cryptography -r tests/release/macos-intel.txt
python -m pip install --only-binary=:all: -r tests/release/requirements.txt
```

Windows 脚本中的 `'--'` 需要保留引号，才能让 PowerShell 将 Cargo 的 `--locked` 参数传过 pnpm 脚本和 Tauri CLI。可用 `pwsh -NoProfile -File tests/release/windows-args.ps1` 检查。

| 检查 | 覆盖范围 |
| --- | --- |
| Windows | 静默安装、仅启动 GUI 的首次连接、三个 x64 程序、版本、登录快捷方式目标和参数、用户注册表、默认命名管道、运行时阻止覆盖、同版重装、卸载及配置保留 |
| macOS | DMG 校验与挂载、复制 APP、三个 Mach-O 程序架构、签名、实际注册和卸载 LaunchAgent、默认 Unix socket、用 ZIP 替换 APP 后再次启停、移除 APP 后保留配置 |
| 两个平台 | 使用独立测试条目检查原生凭据写入、Daemon 读取接口、删除和缺失错误。启动已安装的 GUI 进程并在强制退出后验证四种 SSH 隧道 |

涉及登录启动项和默认配置的测试仅允许在干净的 GitHub 托管账户运行。本地 macOS 打包只测试临时应用和隔离的转发进程。手动验收需另行记录从真实旧版升级、实际注销再登录、窗口显示、托盘菜单、网络切换及休眠唤醒。每条记录应包含提交、包的 SHA256、系统版本和结果。

## 签名和发布

[Release packages 工作流](../.github/workflows/release.yml) 的手动运行只生成试构建，不创建 Release。推送与源码匹配的 `v*` 标签时，所有原生任务通过后才会汇总生成签名发布草稿。维护者完成实际桌面检查后手动发布。工作流不会自动发布为 Latest，也不会覆盖已有 Release。

创建标签前，先确认候选提交的原生测试和全平台试构建均通过，并核对待发布版本与发布说明。仓库管理员应预先配置下表的两个 GitHub Environments 和对应凭据。建议对标签和 GitHub Environments 启用受保护的维护者审批。凭据只放在对应环境，绝不提交到仓库。以下变量名与工作流一致。

| 环境 | Secrets | Variables |
| --- | --- | --- |
| release-signing（Windows） | `WINDOWS_CERTIFICATE_BASE64`、`WINDOWS_CERTIFICATE_PASSWORD` | `WINDOWS_CERT_THUMBPRINT` |
| release-signing（macOS） | `MACOS_CERTIFICATE_BASE64`、`MACOS_CERTIFICATE_PASSWORD`、`NOTARY_KEY_BASE64` | `MACOS_IDENTITY`、`NOTARY_KEY_ID`、`NOTARY_ISSUER` |
| release | `RELEASE_GPG_KEY`、`RELEASE_GPG_PASSPHRASE` | `RELEASE_GPG_FINGERPRINT` |

正式任务先完成 Cargo、pnpm 和 Tauri 编译，再导入平台签名证书。Windows 流程使用 PFX 和 [SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool)，校验证书指纹，签署三个程序、卸载器和安装程序。只支持可导入的证书，硬件私钥或云签名服务需另行接入。macOS 使用 Developer ID Application P12 证书和 App Store Connect API 的 P8 密钥，按[公证流程](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow)分别提交 APP、DMG 并附加公证票据。上述证书和密钥文件均使用 Base64 编码。发布清单签名使用 Base64 编码的 GPG 私钥导出和 40 位大写主密钥指纹。

维护者须通过独立可信渠道分发公钥和指纹。用户核对签名者后验证总清单和下载的文件，完整下载时可执行以下命令。

```sh
gpg --verify SHA256SUMS.asc SHA256SUMS
sha256sum -c SHA256SUMS
```

单独下载一个包时，将计算出的 SHA256 与已验签清单中的对应记录比较。随包的 `.sha256` 便于单独检查传输完整性。Linux 原生包使用总清单的 GPG 签名，没有配置 APT 或 DNF 仓库签名。

正式发布前还需在实体或原生桌面上验证 GNOME、KDE、Windows 和 macOS 的托盘、登录启动、系统凭据、休眠恢复、已有安装升级和卸载，记录平台、系统版本、包哈希和测试结果。
