export const labels = {
  Stopped: '已停止',
  Starting: '启动中',
  Connecting: '连接中',
  Authenticating: '认证中',
  StartingForward: '建立转发',
  Running: '运行中',
  Reconnecting: '重连中',
  Stopping: '停止中',
  Failed: '失败',
} as const
export const modes = {
  local_tcp: '本地 TCP',
  remote_tcp: '远程 TCP',
  local_socks5: '本地 SOCKS5',
  remote_socks5: '远程 SOCKS5',
} as const
export type Mode = keyof typeof modes
export interface Profile {
  name?: string
  host: string
  port?: number
  username: string
  auth: 'password' | 'publickey'
  host_key_sha256?: string
  password_secret_ref?: string
  passphrase_secret_ref?: string
  private_key_file?: string
  connect_timeout_secs?: number
  keepalive_interval_secs?: number
}
export interface Endpoint {
  host?: string
  port: number
}
export interface Rule {
  name?: string
  server: string
  type: Mode
  listen: Endpoint
  destination?: Endpoint
  auto_start?: boolean
  auto_reconnect?: boolean
  enabled?: boolean
  max_retries?: number
}
export interface Config {
  version: 1
  servers: Record<string, Profile>
  tunnels: Record<string, Rule>
}
export interface Status {
  id: string
  state: keyof typeof labels
  retries: number
  error: string | null
  running_since_unix: number | null
}
export interface Snapshot {
  desktop: {
    document: Config
    revision: string
    editable: boolean
    path: string
    events: (Status & { time: number })[]
  }
  tunnels: Status[]
}
export type Page = 'tunnels' | 'servers' | 'logs' | 'settings'
export type Kind = 'tunnels' | 'servers'
export type Draft = { kind: Kind; id: string; doc: Config; revision: string; remove?: boolean }
export function address(e: Endpoint) {
  const host = e.host || '127.0.0.1'
  return (host.includes(':') ? '[' + host + ']' : host) + ':' + e.port
}
export function inactive(state: Status['state']) {
  return state === 'Stopped' || state === 'Failed'
}
export function describe(error: unknown) {
  const messages: Record<string, string> = {
    CONFIG_CONFLICT: '配置已在其他位置修改。请重新打开编辑器，若文件由外部修改请重启后台服务。',
    CONFIG_INVALID: '配置无效，请检查地址、端口、指纹和凭据引用。',
    CONFIG_WRITE_FAILED: '无法写入配置，请检查目录权限和磁盘空间。',
    CONFIG_READ_ONLY: '当前服务仅支持查看配置。',
    TUNNEL_ACTIVE: '请先停止所有受影响的隧道。',
    ACCESS_DENIED: '无法访问本地接口，请检查目录权限和运行用户。',
    OFFLINE: '请确认当前用户的 tunnelxd 已启动。',
    WINDOWS_OFFLINE: '点击“重新连接”启动后台服务。如果仍未连接，请从开始菜单打开 TunnelX Daemon。',
    BUSY: '请求过多，请稍后再试。',
    'Method not found': '后台服务版本过低，请升级 tunnelxd。',
    'Incompatible API version': '后台服务接口版本不兼容，请更新 TunnelX。',
    SECRET_INVALID: '凭据格式无效，请检查凭据内容。',
    SSH_CHANNEL_OPEN_FAILED: 'SSH 通道建立失败，请检查转发策略。',
    SSH_HOSTKEY_UNKNOWN: '请核对并填写主机公钥指纹。',
    SSH_HOSTKEY_MISMATCH: '主机指纹发生变化，连接已拒绝。请向管理员核实。',
    SSH_AUTH_FAILED: '认证失败，请检查用户名和凭据。',
    SECRET_NOT_FOUND: '未找到凭据或私钥，请检查凭据引用和路径。',
    SECRET_ACCESS_DENIED: '凭据权限不足，请检查文件所有者和权限。',
    LOCAL_PORT_IN_USE: '本地端口已占用，请更换监听端口。',
    REMOTE_FORWARD_DENIED: '远端拒绝转发，请检查 sshd 策略和端口。',
    SSH_CONNECTION_FAILED: '连接失败，请检查主机地址和网络。',
  }
  return messages[String(error)] || String(error)
}
