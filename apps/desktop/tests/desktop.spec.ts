import { expect, test } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    let doc = { servers: {}, tunnels: {}, version: 1 }
    let revision = 1
    const options = new URLSearchParams(location.search)
    const running = new Set<string>()
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        transformCallback: () => 1,
        invoke: async (
          method: string,
          {
            command,
            reconnect,
          }: { reconnect?: boolean; command: { action: string; value: string | { revision: string; document: typeof doc } } },
        ) => {
          if (method !== 'dispatch') return 1
          if (options.has('offline')) throw 'OFFLINE'
          if (options.has('windows') && !reconnect) throw 'WINDOWS_OFFLINE'
          const { action, value } = command
          if (action === 'replace' && typeof value !== 'string') {
            if (options.has('conflict') || String(revision) !== value.revision) throw 'CONFIG_CONFLICT'
            doc = JSON.parse(JSON.stringify(value.document))
            revision++
          }
          if (action === 'start') running.add(String(value))
          if (action === 'stop') running.delete(String(value))
          return {
            api_version: 1,
            desktop: {
              document: structuredClone(doc),
              revision: String(revision),
              editable: !options.has('readonly'),
              path: '/test/config.toml',
              events: [],
            },
            tunnels: Object.keys(doc.tunnels).map((id) => ({
              id,
              state: running.has(id) ? 'Running' : 'Stopped',
              retries: 0,
            })),
          }
        },
      },
    })
  })
  await page.setViewportSize({ width: 1160, height: 760 })
  await page.goto('/')
})

test('configure a host, create and control a tunnel, inspect forms and delete', async ({ page }) => {
  await page.getByRole('button', { name: '添加主机' }).click()
  await page.getByLabel('主机 ID').fill('prod')
  await page.getByLabel('主机地址').fill('example.org')
  await page.getByLabel('用户名').fill('admin')
  await page.getByLabel('主机指纹').fill('SHA256:' + 'A'.repeat(43))
  await page.getByLabel('密码凭据引用').fill('prod.password')
  await page.getByRole('button', { name: '保存主机' }).click()
  await page.getByRole('button', { name: '隧道', exact: true }).click()
  await page.getByRole('button', { name: '新建隧道' }).last().click()
  await page.getByLabel('隧道 ID').fill('db')
  await page.getByLabel('隧道类型').selectOption('remote_socks5')
  await expect(page.getByLabel('目标地址')).toHaveCount(0)
  await page.getByLabel('监听地址').fill('0.0.0.0')
  await page.getByRole('button', { name: '保存隧道' }).click()
  await expect(page.getByText(/仅允许回环/)).toBeVisible()
  await page.getByLabel('监听地址').fill('127.0.0.1')
  await page.getByRole('button', { name: '保存隧道' }).click()
  await expect(page.getByText('SOCKS5 CONNECT')).toBeVisible()
  await page.getByRole('button', { name: '启动', exact: true }).click()
  await expect(page.getByRole('button', { name: '停止', exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: '编辑' })).toBeDisabled()
  await page.getByRole('button', { name: '停止', exact: true }).click()
  await page.getByRole('button', { name: '编辑' }).click()
  for (const type of ['local_tcp', 'remote_tcp', 'local_socks5', 'remote_socks5']) {
    await page.getByLabel('隧道类型').selectOption(type)
    await expect(page.getByLabel('目标地址')).toHaveCount(type.endsWith('tcp') ? 1 : 0)
  }
  await page.getByLabel('隧道类型').selectOption('remote_tcp')
  await page.getByLabel('目标地址').fill('localhost')
  await page.getByRole('button', { name: '保存隧道' }).click()
  await expect(page.getByText('本地目标')).toBeVisible()
  await page.getByRole('button', { name: '编辑' }).click()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('button', { name: '编辑' })).toBeFocused()
  await page.getByRole('button', { name: '删除' }).click()
  await page.getByRole('button', { name: '确认删除' }).click()
  await expect(page.getByText('还没有隧道')).toBeVisible()
})

test('read-only and disconnected daemons offer no configuration writes', async ({ page }) => {
  await page.goto('/?readonly')
  await expect(page.getByText(/当前配置只读/)).toBeVisible()
  await expect(page.getByRole('button', { name: '添加主机' })).toHaveCount(0)
  await page.goto('/?offline')
  await expect(page.getByRole('heading', { name: '未连接到后台服务' })).toBeVisible()
  await page.getByRole('button', { name: '重新连接' }).click()
  await expect(page.getByRole('button', { name: '重新连接' })).toBeEnabled()
})

test('a rejected revision preserves the private key draft', async ({ page }) => {
  await page.goto('/?conflict')
  await page.getByRole('button', { name: '添加主机' }).click()
  await page.getByLabel('主机 ID').fill('prod')
  await page.getByLabel('主机地址').fill('example.org')
  await page.getByLabel('用户名').fill('admin')
  await page.getByLabel('认证方式').selectOption('publickey')
  await expect(page.getByLabel('密码凭据引用')).toHaveCount(0)
  await page.getByLabel('主机指纹').fill('SHA256:' + 'A'.repeat(43))
  await page.getByLabel('私钥文件路径').fill('/home/user/.ssh/id_ed25519')
  await page.getByLabel('口令凭据引用').fill('prod.phrase')
  await page.getByRole('button', { name: '保存主机' }).click()
  await expect(page.getByRole('alert')).toContainText('配置已在其他位置修改')
  await expect(page.getByLabel('口令凭据引用')).toHaveValue('prod.phrase')
})

test('small window, settings and log filtering survive reload', async ({ page }) => {
  await page.setViewportSize({ width: 780, height: 540 })
  await page.getByRole('button', { name: '偏好设置' }).click()
  await page.getByLabel('启动首页').selectOption('servers')
  await page.getByLabel('系统通知').check()
  await page.getByLabel('日志显示级别').selectOption({ label: '仅错误' })
  await page.reload()
  await expect(page.getByRole('heading', { name: 'SSH 主机', exact: true })).toBeVisible()
  await page.getByRole('button', { name: '运行日志' }).click()
  await expect(page.getByLabel('仅错误')).toBeChecked()
  await page.getByRole('button', { name: '偏好设置' }).click()
  await expect(page.getByLabel('系统通知')).toBeChecked()
  expect(await page.evaluate(() => document.body.scrollWidth)).toBeLessThanOrEqual(780)
})

test('Windows first-launch recovery connects to the desktop service', async ({ page }) => {
  await page.goto('/?windows')
  await expect(page.getByText(/开始菜单.*TunnelX Daemon/)).toBeVisible()
  await expect(page.getByText(/tunnelxd --desktop/)).toHaveCount(0)
  await page.getByRole('button', { name: '重新连接' }).click()
  await expect(page.getByRole('button', { name: '添加主机' })).toBeEnabled()
})
