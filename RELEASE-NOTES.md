# TunnelX 0.3.0

本版将命令行、后台服务和桌面应用的版本统一为 0.3.0。配置格式和本地 API 仍使用版本 1。升级前请备份配置、密钥和服务覆盖文件。重启后台服务会断开现有连接，只有启用自动启动的隧道会自动恢复。

## 选择安装包

| 使用环境 | 文件 | 安装后 |
| --- | --- | --- |
| Linux Server x86_64 / aarch64 | `tunnelx-server-*.tar.gz`、`.deb` 或 `.rpm` | 配置 `/etc/tunnelx/config.toml` 和凭据，再启用 `tunnelx.service` |
| Linux Desktop x86_64 / aarch64 | `tunnelx-desktop-*.deb`、`.rpm` 或 `.AppImage` | 原生包使用 `systemctl --user enable --now tunnelxd.service`，AppImage 先运行 `--daemon`，再单独打开界面 |
| Windows x64 | `tunnelx-desktop-*-windows-x86_64.exe` | 安装到当前用户目录。首次使用从开始菜单先启动 TunnelX Daemon，再打开 TunnelX |
| macOS Intel / Apple Silicon | 按架构选择 `.dmg` 或 `.app.zip` | 将 TunnelX.app 复制到“应用程序”，运行下方命令注册用户服务 |

```sh
/Applications/TunnelX.app/Contents/Resources/manage-daemon.sh install
```

Linux 的系统包和桌面包共享命令名，一台机器请选择一种。AppImage 仍需系统提供 WebKitGTK 4.1、GTK 3、D-Bus 和 Ayatana AppIndicator。Windows 需要 WebView2。桌面关闭窗口默认隐藏到托盘，退出界面不会停止隧道。保存桌面配置会重新生成 TOML，原有注释和排版不会保留。

## 校验和升级

正式发行资产包含每个文件的 `.sha256`、总清单 `SHA256SUMS` 和签名 `SHA256SUMS.asc`。通过独立可信渠道核对维护者的公钥指纹后验签，再比对所下载文件在已签名清单中的 SHA256。试构建没有正式发布签名。

升级或卸载桌面端前先退出界面、停止后台服务。Linux 和 Windows 可使用原包管理器或安装程序升级。macOS 先运行 `manage-daemon.sh uninstall`，替换应用后重新执行 `install`。卸载保留用户配置、凭据和私钥。Linux Server 升级后先确认配置有效，再手动重启服务。
