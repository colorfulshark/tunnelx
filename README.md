# TunnelX

TunnelX 是 Rust 编写的 SSH 隧道管理器。`tunnelxd` 独占 SSH 会话和监听端口。CLI 与 Tauri 2 桌面应用共享本地 IPC，退出任一客户端都不会中断转发。产品运行时不需要系统 SSH 客户端。

## Phase 3 跨平台发行

当前版本为 0.3.0。服务端和桌面端分别打包，提供 Linux x86_64、Linux ARM64、Windows x64 和 macOS 双架构的原生构建任务。参阅[安装、升级、卸载和签名指南](packaging/README.md)及[发布说明](RELEASE-NOTES.md)。可单独运行 [Windows 和 macOS 原生安装验收](packaging/README.md#windows-和-macos-原生验收)，或手动触发 Release packages 工作流进行全平台试构建。正式标签构建签署安装包和总清单，汇总到待审核的发布草稿。

## 桌面版

[桌面构建、凭据和用户登录启动指南](apps/desktop/README.md) 介绍了主机管理、四种隧道、状态日志、系统通知和托盘操作。Linux Server 构建仍然不依赖桌面或 D-Bus。桌面版本中，关闭窗口会隐藏到托盘，托盘可打开窗口、单独或批量启停隧道、退出界面。

在已安装开发依赖的 Linux 桌面，从仓库根目录执行 `make desktop-build`，分别在两个终端运行以下命令。

```sh
target/debug/tunnelxd --desktop
```

```sh
apps/desktop/src-tauri/target/debug/tunnelx-gui
```

当前使用严格预置主机指纹和定时快照。尚未提供交互式指纹探测、推送订阅。Linux 虚拟桌面已验证原生托盘和退出界面后继续转发，其他桌面环境的实测范围见桌面指南。

## Linux Server 安装

以下示例使用 `make package` 生成的兼容包，在 Debian 13 x86_64 和 systemd 257 上测试。版本化发行包的文件名和解压目录为 `tunnelx-server-0.3.0-linux-<arch>` 加对应扩展名。原生 DEB/RPM 安装请参阅[发行指南](packaging/README.md)。校验包后在解压目录运行安装脚本。

```sh
sha256sum -c tunnelx-linux-x86_64.tar.gz.sha256
tar -xzf tunnelx-linux-x86_64.tar.gz
cd tunnelx-linux-x86_64
sudo ./install.sh
```

脚本创建专用系统用户 `tunnelx`，安装二进制到 `/usr/local/bin`，服务单元到 `/usr/local/lib/systemd/system`。首次安装创建空配置，保留已有配置。服务需显式启用。校验和仅用于检查文件完整性，请使用可信来源的安装包。

### 1. 配置主机和隧道

参照包内 `example.toml` 或源码的 `packaging/linux/example.toml`，用 `sudoedit /etc/tunnelx/config.toml` 填写实际值。以下示例将本机 15432 转发到 SSH 服务器上的 PostgreSQL。

```toml
version = 1

[servers.prod]
host = "ssh.example.org"
username = "tunnel-user"
auth = "password"
password_secret_ref = "prod.password"
# 填写自己核对过的真实指纹后取消注释
# host_key_sha256 = "SHA256:..."

[tunnels.db]
server = "prod"
type = "local_tcp"
listen = { port = 15432 }
destination = { host = "127.0.0.1", port = 5432 }
auto_start = true
```

通过服务器管理员或可信控制台核对 Ed25519 主机公钥的完整 SHA256 指纹。缺少指纹会拒绝连接并报告 `SSH_HOSTKEY_UNKNOWN`，变化时报告 `SSH_HOSTKEY_MISMATCH`。更新指纹前应独立核实变更。当前仅测试并启用 Ed25519 主机密钥和用户密钥。

| type | 监听端 | 目标地址 | 连接目标的一侧 |
|---|---|---|---|
| `local_tcp` | 本机 | 必填 destination | SSH 服务器 |
| `remote_tcp` | SSH 服务器 | 必填 destination | 本机 |
| `local_socks5` | 本机 | SOCKS5 CONNECT 提供 | SSH 服务器 |
| `remote_socks5` | SSH 服务器 | SOCKS5 CONNECT 提供 | SSH 服务器 |

Remote SOCKS5 由本机在 `forwarded-tcpip` 上处理握手，再通过同一会话的 `direct-tcpip` 连接目标。sshd 必须允许两种通道。它无法访问仅本机可达的目标。只支持 TCP CONNECT、IPv4、IPv6 和 ASCII 域名。SOCKS5 未开启认证，仅允许回环地址。远端请使用遵守请求地址的 sshd 策略，避免强制通配监听。

- `listen.host` 默认 `127.0.0.1`，可显式指定 IP。非回环 TCP 监听会向网络暴露端口。端口范围 1–65535。
- 主机端口默认 22，`connect_timeout_secs` 默认 15，`keepalive_interval_secs` 默认 30。
- 隧道默认 `enabled=true`、`auto_start=false`、`auto_reconnect=true`。传输错误和超时按 1 至 60 秒指数退避，附加抖动。可用 `max_retries` 限制一次手动启动后的累计重试数，默认无限。认证失败、指纹错误、端口冲突和转发被拒绝需人工处理。
- 最多 128 个主机和 128 条隧道。每条隧道最多同时转发 48 条连接，进程上限 256。配置上限 1 MiB。ID 和凭据名限 1 至 64 个 ASCII 字母、数字、点、下划线或短横线，不能以点开头。

### 2. 配置凭据

密码与私钥口令使用 [systemd Credentials](https://systemd.io/CREDENTIALS/)。示例在部署机器上使用主机密钥加密凭据，交互输入不进命令参数。使用支持管道错误检查的 Bash 执行。

```bash
sudo -v
set -o pipefail
systemd-ask-password "SSH password" | sudo systemd-creds encrypt --with-key=host --name=prod.password - /etc/tunnelx/prod.password.cred
sudo systemctl edit tunnelx
```

在服务覆盖文件中添加以下内容，名称须与配置引用完全一致。

```ini
[Service]
LoadCredentialEncrypted=prod.password:/etc/tunnelx/prod.password.cred
```

若使用公钥，移除 `password_secret_ref`，改用下面的认证字段。未加密的私钥省略 `passphrase_secret_ref`。有口令时按上面的方法为 `prod.passphrase` 单独配置凭据。

```toml
auth = "publickey"
private_key_file = "/etc/tunnelx/id_ed25519"
passphrase_secret_ref = "prod.passphrase"
```

将私钥交给 `tunnelx` 用户持有，权限设为 `0600`。服务启用了 `ProtectHome=true`，不能依赖登录用户家目录。配置中只存绝对路径和凭据名，禁用明文密码字段。

### 3. 运行和维护

```sh
sudo -u tunnelx /usr/local/bin/tunnelx config validate
sudo systemctl enable --now tunnelx
sudo -u tunnelx /usr/local/bin/tunnelx --socket /run/tunnelx/control.sock status --json
sudo -u tunnelx /usr/local/bin/tunnelx --socket /run/tunnelx/control.sock tunnel restart db
sudo journalctl -u tunnelx -f
```

`config validate` 检查格式、引用和监听规则，不会读取凭据或连接服务器。启动命令异步返回，使用 `status` 确认进入 `Running`。修改 TOML 或轮换凭据后执行 `sudo systemctl restart tunnelx`，修改 unit 后先执行 `sudo systemctl daemon-reload`。服务重启会断开已有连接，仅恢复启用了自动启动的隧道。

升级时从新包再次运行 `sudo ./install.sh`，校验配置并重启服务。卸载时在包目录运行 `sudo ./uninstall.sh`。卸载会停止并禁用服务，移除程序与服务单元，保留服务用户、配置、凭据、覆盖文件和状态目录。

## 前台运行和 CLI

两个终端使用同一用户。先填写配置。默认从 `CREDENTIALS_DIRECTORY` 读取 systemd 凭据。仅在显式指定 `--credentials-dir` 时使用文件目录，每个引用对应一个同名文件。目录和文件须属当前用户，权限建议分别为 `0700` 和 `0600`。凭据为单行 UTF-8，最多 4096 字节。文件缺失、为空或权限过宽时直接失败。

```sh
./tunnelx config validate ./config.toml
./tunnelxd --config ./config.toml --credentials-dir ./credentials
```

```sh
./tunnelx status
./tunnelx tunnel start db
./tunnelx tunnel stop db
./tunnelx tunnel restart db
./tunnelx tunnel start-all
./tunnelx tunnel stop-all
./tunnelx status --json
```

使用 SIGINT 或 SIGTERM 停止 Daemon。默认 socket 为 `$XDG_RUNTIME_DIR/tunnelx/control.sock`，缺少 XDG 时使用 `/tmp/tunnelx-<uid>/control.sock`。两端可用 `--socket` 指定相同路径。父目录仅允许所属用户访问，socket 权限为 `0600`，双方检查对端 UID。

IPC 使用 JSON-RPC 2.0，每个连接一问一答，消息以换行结尾。请求和桌面响应上限为 4 MiB，普通状态响应仍限 64 KiB。请求使用整数 ID 和 `params.api_version=1`。支持 `status.snapshot`、`tunnel.start`、`tunnel.stop`、`tunnel.restart`、`tunnel.start_all`、`tunnel.stop_all`。单条操作另需 `params.id`。快照提供状态、最近错误码、重试次数和进入运行态的 Unix 时间。

桌面客户端使用 `desktop.snapshot` 获取配置、版本、只读标志和最近 200 条脱敏事件。`config.replace` 额外需要 `params.revision` 和 `params.document`，仅限以 `--desktop` 启动的服务。配置文件上限为 1 MiB。服务拒绝覆盖过期版本或改变正在运行的主机、隧道。Windows 使用当前用户的 Named Pipe，Linux 和 macOS 使用 Unix socket。

## 从源码构建和测试

需要 Rust stable（最低 1.89）、C 工具链、CMake 和 Make。SSH 使用锁定的 russh 0.67.1 和单一 aws-lc-rs 后端。建议在仓库根目录执行以下命令。

```sh
make check
make integration
make package
make systemd-test
```

- `check` 执行 fmt、Clippy、工作区测试和编译检查。
- `integration` 需要 Docker、Python 3 和测试用 ssh-keygen。测试在隔离的 OpenSSH Server 上验证三种认证、四种隧道、失败路径、半关闭、大流量、重连与停止。Daemon 运行时 PATH 被清空。
- `package` 在 `target/dist` 生成 Linux x86_64 tar.gz 和 SHA256 文件。
- `systemd-test` 另需 QEMU 和可用的 KVM。仅通过此入口运行服务测试，它在一次性无外网 Debian 虚拟机中安装服务、注入加密凭据、测试进程恢复并重复卸载。不要在宿主机直接执行客户机脚本。
