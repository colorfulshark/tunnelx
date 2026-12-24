# TunnelX 桌面版

桌面应用由两个独立进程组成。先以当前用户运行 `tunnelxd --desktop`，再打开 `tunnelx-gui`。CLI、窗口和托盘都通过同一个本地接口控制隧道。关闭窗口会隐藏到托盘，重新启动应用或在托盘中选择“打开 TunnelX”可以恢复窗口。“退出界面”只退出 GUI。“全部停止”会断开所有隧道，但保留后台服务。

## 从源码运行

使用 Rust stable、C/C++ 工具链、CMake、Node.js 24 和 pnpm 12。Linux 需要 WebKitGTK 4.1、GTK 3、Ayatana AppIndicator、D-Bus 和 librsvg 开发包。Windows 使用 MSVC、NASM 和 WebView2，macOS 使用 Xcode 命令行工具。应用使用独立的 Cargo 清单和锁文件，Linux Server 工作区不会链接 WebKitGTK。

在仓库根目录运行以下命令。

```sh
cargo build --locked --workspace --features tunnelx-daemon/desktop-keyring
cd apps/desktop
pnpm install --frozen-lockfile
pnpm tauri build --debug --no-bundle
```

分别在两个终端从仓库根目录运行这两个程序，Windows 下二进制带有 `.exe` 扩展名。

```sh
target/debug/tunnelxd --desktop
```

```sh
apps/desktop/src-tauri/target/debug/tunnelx-gui
```

开发时也可以进入 `apps/desktop` 运行 `pnpm tauri dev`。单独运行 `pnpm dev` 只有浏览器界面，无法访问 Tauri 本地接口。发行模式使用 `cargo build --release --workspace --locked --features tunnelx-daemon/desktop-keyring` 和 `pnpm tauri build --no-bundle`，输出分别位于两个 `target/release` 目录。完整安装包和签名流程见[发行指南](../../packaging/README.md)。

## 配置第一条隧道

1. 先在系统凭据管理器中创建引用。假设引用名为 `prod.password`，服务名固定为 `dev.tunnelx.desktop`。私钥口令可以使用另一个引用。不要在界面、配置文件、命令参数中输入密码正文。
   - Linux Desktop 需要已解锁的 Secret Service。使用下方命令，在交互提示中输入密码。Linux 的 `desktop-keyring` 构建特性必须启用才能读取密钥环。
   - macOS 在钥匙串中创建密码项目，服务为 `dev.tunnelx.desktop`，账户为引用名。
   - Windows 在凭据管理器中添加普通凭据，地址为 `prod.password.dev.tunnelx.desktop`，用户名为 `prod.password`。
   - Unix 也可显式传入 `--credentials-dir /绝对路径` 使用当前用户独占的目录和文件，权限分别为 0700、0600。找不到凭据时不会尝试其他后端。
2. 点击“添加主机”，填写用户名、主机地址和从可信渠道核实的完整 `SHA256:…` 指纹。选择密码引用或本机私钥绝对路径。加密私钥还需口令引用。Windows 私钥使用本地盘符路径，需自行限制文件 ACL。
3. 进入“隧道”，点击“新建隧道”。本地 TCP 和远程 TCP 需要固定目标。两个 SOCKS5 模式仅支持回环监听与 TCP CONNECT。远程 SOCKS5 由远端接入，客户端处理握手，再通过 SSH 连接动态目标。
4. 保存后点击“启动”。“自动启动”在下次服务启动时生效。状态、启动时间、重试次数和错误码都来自 Daemon。窗口和托盘每 2 秒刷新快照，重连后重新读取。“运行日志”显示当前进程最近 200 条状态变更。偏好设置可选启动首页、通知、日志过滤级别，并显示当前配置路径。通知默认关闭，实际投递取决于系统权限和通知服务。

```sh
secret-tool store --label=TunnelX service dev.tunnelx.desktop username prod.password target default
```

首次运行 `--desktop` 会创建用户配置。Linux 默认在 `$XDG_CONFIG_HOME/tunnelx/config.toml`（未设置时使用 `~/.config/tunnelx/config.toml`），macOS 在 `~/Library/Application Support/tunnelx/config.toml`，Windows 在 `%APPDATA%\tunnelx\config.toml`。可用 `--config` 覆盖。Unix 配置目录必须归当前用户所有并禁止其他用户访问。普通 Daemon 对桌面配置请求只读，仍可控制隧道。

每次保存会校验整个配置、核对版本和磁盘原文，再以新 TOML 替换文件。**手写注释和原排版会丢失**。请使用单独的桌面配置，避免与外部编辑器并发写入。遇到版本冲突请关闭编辑器重新打开，若手工改动了文件先重启服务。修改主机或隧道前需停止相关隧道，其他活动连接不受影响。删除主机前先移除其关联隧道。

自定义 IPC 时，给 Daemon 和 CLI 传递相同的 `--socket`，并为 GUI 设置 `TUNNELX_SOCKET`。Unix 使用私有目录内的 socket 路径，Windows 使用 1 至 64 个字母、数字、点、下划线或短横线组成的本地管道名称，默认 `control`。Windows 管道按账户 SID 分隔，显式设置用户 ACL，并在客户端检查管道所有者。

## 用户登录时启动后台服务

以下步骤可选，只注册 Daemon。先退出手动启动的 Daemon，避免同一接口重复绑定。所有命令从仓库根目录执行。

### Linux systemd 用户单元

```sh
install -Dm755 target/release/tunnelxd "$HOME/.local/bin/tunnelxd"
install -Dm644 packaging/desktop/tunnelxd.service "$HOME/.config/systemd/user/tunnelxd.service"
systemctl --user daemon-reload
systemctl --user enable --now tunnelxd.service
systemctl --user status tunnelxd.service
```

停用时执行 `systemctl --user disable --now tunnelxd.service`。GNOME 可能需要 AppIndicator 扩展才能显示托盘菜单。

### macOS LaunchAgent

```sh
mkdir -p "$HOME/.local/bin" "$HOME/Library/LaunchAgents"
install -m755 target/release/tunnelxd "$HOME/.local/bin/tunnelxd"
agent="$HOME/Library/LaunchAgents/dev.tunnelx.daemon.plist"
install -m644 packaging/desktop/dev.tunnelx.daemon.plist "$agent"
plutil -remove ProgramArguments.0 "$agent"
plutil -insert ProgramArguments.0 -string "$HOME/.local/bin/tunnelxd" "$agent"
launchctl bootstrap "gui/$(id -u)" "$agent"
```

卸载时先执行 `launchctl bootout "gui/$(id -u)" "$agent"`，然后移除该 plist。

### Windows 用户启动项

NSIS 安装版已配置登录启动。安装后可直接打开 TunnelX，首次连接或手动重连时会先检查当前用户的默认管道。仅在该管道不存在时，Windows 客户端才会请求启动安装目录中的 `tunnelxd.exe --desktop`。不会在轮询、权限拒绝或指定 `TUNNELX_SOCKET` 时自动启动。开发环境仍需分别启动后台和界面。

从源码单独配置登录启动时执行以下命令。

```powershell
New-Item -ItemType Directory -Force "$env:LOCALAPPDATA\TunnelX"
Copy-Item target\release\tunnelxd.exe "$env:LOCALAPPDATA\TunnelX\tunnelxd.exe"
.\packaging\desktop\startup.ps1
```

下次登录后启动。执行 `.\packaging\desktop\startup.ps1 -Remove` 只移除当前用户的登录快捷方式，不停止当前服务。

## 测试

- Linux 在 `apps/desktop` 先运行 `pnpm install --frozen-lockfile`、`pnpm exec playwright install chromium`，也可用 `CHROME_BIN` 指向已安装的 Chromium。
- 仓库根目录执行 `make check`、`make desktop-check`。后者还运行 GUI 的 lint、类型检查、构建、Playwright、Tauri 静态检查与测试、桌面 IPC 黑盒测试。
- `make desktop-integration` 需要 Docker、Xvfb、xauth、Openbox、xdotool、dbus-run-session、Python 3 及 dbus、gi 模块、测试用 ssh-keygen。它会构建调试版，在隔离的会话总线和虚拟显示器上用 StatusNotifierWatcher 读取原生菜单、启停隧道并验证退出界面后真实 SSH 仍可转发。不要在工作桌面直接执行 `tests/tray.py`。
- `tests/desktop_service.sh` 需要正在运行的 systemd 用户管理器。它以临时用户单元测试启动、CLI 查询和停止清理，不配置自启动。
- 原生 GNOME、KDE、Windows、macOS 的托盘显示、通知投递和登录启动仍需分别验证。
