<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import {
  Waypoints,
  Server,
  ScrollText,
  Settings2,
  Power,
  Plus,
  Play,
  Square,
  RotateCw,
  Pencil,
  Trash2,
  Search,
  Globe2,
  ArrowDownLeft,
  ArrowUpRight,
  Monitor,
  Radio,
  Unplug,
  X,
} from 'lucide-vue-next'
import ConfigEditor from './ConfigEditor.vue'
import {
  address,
  describe,
  inactive,
  labels,
  modes,
  type Draft,
  type Kind,
  type Page,
  type Snapshot,
  type Config,
} from './model'

const pages = {
  tunnels: ['隧道', Waypoints],
  servers: ['SSH 主机', Server],
  logs: ['运行日志', ScrollText],
  settings: ['偏好设置', Settings2],
} as const
const landing = ref<Page>(localStorage.getItem('landing') === 'servers' ? 'servers' : 'tunnels')
const notify = ref(localStorage.getItem('notifications') === 'true')
const errorsOnly = ref(localStorage.getItem('errorsOnly') === 'true')
const page = ref<Page>(landing.value)
const snapshot = ref<Snapshot>()
const offlineCode = ref('')
const offline = computed(() => describe(offlineCode.value))
const failure = ref('')
const busy = ref(false)
const query = ref('')
const filter = ref('')
const selected = ref({ servers: '', tunnels: '' })
const draft = ref<Draft>()
const desktop = computed(() => snapshot.value?.desktop)
const doc = computed(() => desktop.value?.document)
const kind = computed<Kind>(() => (page.value === 'servers' ? 'servers' : 'tunnels'))
const tunnels = computed(() => kind.value === 'tunnels')
const statuses = computed(() => new Map(snapshot.value?.tunnels.map((s) => [s.id, s])))
const running = computed(() => snapshot.value?.tunnels.filter((s) => s.state === 'Running').length)
const canStart = computed(() =>
  snapshot.value?.tunnels.some((s) => inactive(s.state) && doc.value?.tunnels[s.id]?.enabled !== false),
)
const canStop = computed(() => snapshot.value?.tunnels.some((s) => !inactive(s.state)))
const hostIds = computed(() => Object.keys(doc.value?.servers || {}))
const ids = computed(() => Object.keys(doc.value?.[kind.value] || {}))
const matches = (...parts: (string | undefined)[]) =>
  parts.join(' ').toLowerCase().includes(query.value.trim().toLowerCase())
const visible = computed(() =>
  ids.value.filter((key) => {
    const { servers, tunnels: rules } = doc.value!
    if (!tunnels.value) return matches(key, servers[key].name, servers[key].host, servers[key].username)
    const r = rules[key]
    return (
      (!filter.value || filter.value === statuses.value.get(key)?.state) &&
      matches(
        key,
        r.name,
        r.server,
        modes[r.type],
        address(r.listen),
        r.destination && address(r.destination),
      )
    )
  }),
)
const current = computed(() =>
  visible.value.includes(selected.value[kind.value]) ? selected.value[kind.value] : visible.value[0],
)
const rule = computed(() => (tunnels.value ? doc.value?.tunnels[current.value] : undefined))
const status = computed(() => (tunnels.value ? statuses.value.get(current.value) : undefined))
const host = computed(() => doc.value?.servers[rule.value?.server || current.value])
const related = computed(() =>
  Object.entries(doc.value?.tunnels || {}).filter(([, r]) => r.server === current.value),
)
const active = (id: string) => {
  const s = statuses.value.get(id)
  return !s || !inactive(s.state)
}
const locked = computed(() =>
  tunnels.value ? active(current.value) : related.value.some(([id]) => active(id)),
)
const events = computed(() =>
  desktop.value?.events
    .filter((e) => (!errorsOnly.value || e.error) && matches(e.id, e.error || '', labels[e.state]))
    .reverse(),
)
const date = (epoch: number) => new Date(epoch * 1000).toLocaleString('zh-CN', { hour12: false })
watch(page, () => {
  query.value = ''
  filter.value = ''
  failure.value = ''
})
watch(landing, (v) => localStorage.setItem('landing', v))
watch(errorsOnly, (v) => localStorage.setItem('errorsOnly', String(v)))
async function notifications() {
  try {
    await invoke('notifications', { enabled: notify.value })
    localStorage.setItem('notifications', String(notify.value))
  } catch {
    failure.value = '无法更新系统通知设置。'
  }
}
function disconnect(reason: string) {
  offlineCode.value = reason
  snapshot.value = undefined
}
function update(view: Snapshot) {
  snapshot.value = view
  offlineCode.value = ''
}
async function run(action: string, value?: unknown, reconnect = false) {
  if (busy.value) return false
  busy.value = true
  failure.value = ''
  try {
    update(await invoke<Snapshot>('dispatch', { command: { action, value }, reconnect }))
    return true
  } catch (e) {
    if (!snapshot.value || String(e) === 'OFFLINE') disconnect(typeof e === 'string' ? e : 'OFFLINE')
    else failure.value = describe(e)
    return false
  } finally {
    busy.value = false
  }
}
const cleanup: UnlistenFn[] = []
onMounted(async () => {
  try {
    cleanup.push(await listen<Snapshot>('desktop-snapshot', (e) => update(e.payload)))
    cleanup.push(await listen<string>('desktop-offline', (e) => disconnect(e.payload)))
    cleanup.push(
      await listen<string>('tray-error', (e) => {
        failure.value = describe(e.payload)
      }),
    )
    await notifications()
  } catch {
    disconnect('OFFLINE')
  }
  await run('desktop')
})
onUnmounted(() => cleanup.forEach((fn) => fn()))
function edit(section: Kind, id = '', remove = false) {
  if (!desktop.value?.editable) return
  failure.value = ''
  draft.value = {
    kind: section,
    id,
    remove,
    revision: desktop.value.revision,
    doc: JSON.parse(JSON.stringify(doc.value)),
  }
}
async function save(document: Config, id: string) {
  if (!draft.value) return
  const { revision, kind, remove } = draft.value
  if (await run('replace', { revision, document })) {
    page.value = kind
    query.value = filter.value = ''
    selected.value[kind] = remove ? '' : id
    draft.value = undefined
  }
}
function add() {
  edit(tunnels.value && !hostIds.value.length ? 'servers' : kind.value)
}
async function quit() {
  try {
    await invoke('quit_gui')
  } catch {
    failure.value = '请在 TunnelX 桌面应用中退出。'
  }
}
function showRelated(id: string) {
  selected.value.tunnels = id
  page.value = 'tunnels'
}
function closeEditor() {
  draft.value = undefined
  failure.value = ''
}
</script>

<template>
  <aside>
    <div class="brand"><img src="/mark.svg" alt="" /><b>TunnelX</b></div>
    <nav>
      <button
        v-for="([name, icon], key) in pages"
        :key="key"
        :title="name"
        :aria-label="name"
        :aria-current="page === key ? 'page' : undefined"
        @click="page = key"
      >
        <component :is="icon" /><span>{{ name }}</span>
      </button>
    </nav>
    <div class="connection" role="status" :title="snapshot ? '后台服务在线' : '后台服务未连接'">
      <i :class="snapshot ? 'Running' : 'Failed'" /><span>{{
        snapshot ? '后台服务在线' : '后台服务未连接'
      }}</span>
    </div>
    <button title="退出界面，保留正在运行的隧道" aria-label="退出界面" @click="quit">
      <Power /><span>退出界面</span>
    </button>
  </aside>
  <main>
    <header>
      <div>
        <h1>{{ pages[page][0] }}</h1>
        <p v-if="page === 'tunnels' && snapshot">{{ ids.length }} 条隧道 · {{ running }} 条运行中</p>
        <p v-else-if="page === 'servers' && snapshot">{{ hostIds.length }} 台主机</p>
        <p v-else-if="page === 'logs'">后台服务最近 200 条状态记录</p>
      </div>
      <div v-if="desktop && ['tunnels', 'servers'].includes(page)" class="actions">
        <template v-if="tunnels && ids.length">
          <button :disabled="busy || !canStart" @click="run('start_all')"><Play />全部启动</button>
          <button :disabled="busy || !canStop" @click="run('stop_all')"><Square />全部停止</button>
        </template>
        <button v-if="desktop.editable && ids.length" class="primary" :disabled="busy" @click="add">
          <Plus />{{ tunnels ? '新建隧道' : '添加主机' }}
        </button>
      </div>
    </header>
    <div v-if="failure && !draft" role="alert" class="bar">
      {{ failure }}<button class="icon" aria-label="关闭提示" @click="failure = ''"><X /></button>
    </div>
    <section v-if="page === 'settings'" class="panel settings">
      <label
        >启动首页<select v-model="landing">
          <option value="tunnels">隧道</option>
          <option value="servers">SSH 主机</option>
        </select></label
      >
      <label
        >系统通知<small>运行、重连或失败时提醒</small
        ><input v-model="notify" type="checkbox" :disabled="!snapshot" @change="notifications"
      /></label>
      <label
        >日志显示级别<select v-model="errorsOnly">
          <option :value="false">全部状态</option>
          <option :value="true">仅错误</option>
        </select></label
      >
      <div>
        服务配置文件<code>{{ desktop?.path || '服务未连接' }}</code>
      </div>
      <div>关闭窗口<small>隐藏到系统托盘。退出界面后，后台服务和隧道继续运行。</small></div>
    </section>
    <section v-else-if="!snapshot" class="panel blank">
      <Unplug :size="42" />
      <h2>{{ offline ? '未连接到后台服务' : '正在连接后台服务' }}</h2>
      <p>{{ offline }}</p>
      <p v-if="offlineCode === 'OFFLINE'">首次使用请先运行 <code>tunnelxd --desktop</code></p>
      <button v-if="offline" :disabled="busy" @click="run('desktop', undefined, true)"><RotateCw />重新连接</button>
    </section>
    <section v-else-if="page === 'logs'" class="panel list">
      <div class="tools">
        <label class="search"
          ><Search /><input
            v-model="query"
            aria-label="搜索日志"
            placeholder="搜索隧道 ID、状态或错误码" /></label
        ><label class="check"><input v-model="errorsOnly" type="checkbox" />仅错误</label>
      </div>
      <div v-for="(event, n) in events" :key="n" class="log">
        <time>{{ date(event.time) }}</time
        ><b>{{ event.id }}</b
        ><span class="badge"><i :class="event.state" />{{ labels[event.state] }}</span
        ><code>{{ event.error }}</code>
      </div>
      <p v-if="!events?.length" class="muted">暂无匹配的日志</p>
    </section>
    <template v-else-if="doc && desktop">
      <p v-if="!desktop.editable" class="notice">
        当前配置只读。要编辑主机和隧道，请连接以 --desktop 模式运行的服务。
      </p>
      <section v-if="!ids.length" class="panel blank">
        <img src="/route.svg" alt="" />
        <h2>{{ tunnels ? '还没有隧道' : '还没有 SSH 主机' }}</h2>
        <template v-if="desktop.editable">
          <p>
            {{
              !hostIds.length
                ? '先添加 SSH 主机，再创建端口转发或 SOCKS5 代理。'
                : '选择一台 SSH 主机，配置监听地址和转发方式。'
            }}
          </p>
          <button class="primary" @click="add">
            <Plus />{{ tunnels && hostIds.length ? '新建隧道' : '添加主机' }}
          </button>
        </template>
      </section>
      <div v-else class="workspace">
        <section class="panel list">
          <div class="tools">
            <label class="search"
              ><Search /><input
                v-model="query"
                type="search"
                aria-label="搜索"
                :placeholder="tunnels ? '搜索隧道、主机或端口' : '搜索名称、地址或用户'"
            /></label>
            <select v-if="tunnels" v-model="filter" aria-label="状态筛选">
              <option value="">全部状态</option>
              <option v-for="(name, key) in labels" :key="key" :value="key">{{ name }}</option>
            </select>
          </div>
          <button
            v-for="key in visible"
            :key="key"
            class="row"
            :aria-pressed="current === key"
            @click="selected[kind] = key"
          >
            <template v-if="tunnels">
              <span class="symbol" :class="doc.tunnels[key].type"
                ><component
                  :is="
                    doc.tunnels[key].type.endsWith('socks5')
                      ? Globe2
                      : doc.tunnels[key].type === 'local_tcp'
                        ? ArrowUpRight
                        : ArrowDownLeft
                  "
              /></span>
              <span class="data"
                ><strong>{{ doc.tunnels[key].name || key }}</strong
                ><small
                  >{{ modes[doc.tunnels[key].type] }} · {{ address(doc.tunnels[key].listen) }}</small
                ><small
                  >{{
                    doc.tunnels[key].destination ? address(doc.tunnels[key].destination!) : '动态目标'
                  }}
                  · {{ doc.tunnels[key].server }}</small
                ></span
              >
              <span v-if="statuses.has(key)" class="badge"
                ><i :class="statuses.get(key)!.state" />{{ labels[statuses.get(key)!.state] }}</span
              >
            </template>
            <template v-else
              ><span class="symbol"><Server /></span
              ><span class="data"
                ><strong>{{ doc.servers[key].name || key }}</strong
                ><small>{{ doc.servers[key].username }}@{{ doc.servers[key].host }}</small></span
              ></template
            >
          </button>
          <p v-if="!visible.length" class="muted">未找到匹配项</p>
        </section>
        <section v-if="current && host" class="panel inspector">
          <div class="bar">
            <h2>{{ doc[kind][current].name || current }}</h2>
            <div v-if="desktop.editable" class="actions">
              <button
                class="icon"
                aria-label="编辑"
                :title="locked ? '请先停止关联隧道' : '编辑'"
                :disabled="busy || locked"
                @click="edit(kind, current)"
              >
                <Pencil />
              </button>
              <button
                class="icon"
                aria-label="删除"
                :title="!tunnels && related.length ? '请先移除关联隧道' : '删除'"
                :disabled="busy || locked || (!tunnels && !!related.length)"
                @click="edit(kind, current, true)"
              >
                <Trash2 />
              </button>
            </div>
          </div>
          <template v-if="rule && status">
            <span class="badge"
              ><i :class="status.state" />{{ labels[status.state] }} · {{ modes[rule.type] }}</span
            >
            <div class="actions controls">
              <button
                v-if="inactive(status.state)"
                class="primary"
                :disabled="busy || rule.enabled === false"
                @click="run('start', current)"
              >
                <Play />{{ rule.enabled === false ? '已禁用' : '启动' }}
              </button>
              <button
                v-else
                :disabled="busy || status.state === 'Stopping'"
                @click="run('stop', current)"
              >
                <Square />停止
              </button>
              <button
                :disabled="busy || inactive(status.state) || status.state === 'Stopping'"
                @click="run('restart', current)"
              >
                <RotateCw />重启
              </button>
            </div>
            <p v-if="status.error" role="alert">
              {{ describe(status.error) }} <code>{{ status.error }}</code>
            </p>
            <div class="route">
              <div>
                <Radio /><span
                  ><small>{{ rule.type.startsWith('remote') ? '远端' : '本地' }}监听</small
                  ><code>{{ address(rule.listen) }}</code></span
                >
              </div>
              <div>
                <Server /><span
                  ><small>SSH 主机 · {{ host.name || rule.server }}</small
                  ><code
                    >{{ host.username }}@{{ address({ host: host.host, port: host.port || 22 }) }}</code
                  ></span
                >
              </div>
              <div>
                <Monitor /><span
                  ><small>{{
                    rule.destination ? (rule.type === 'local_tcp' ? '远端目标' : '本地目标') : '动态目标'
                  }}</small
                  ><code>{{
                    rule.destination ? address(rule.destination) : 'SOCKS5 CONNECT'
                  }}</code></span
                >
              </div>
            </div>
            <dl>
              <dt>隧道 ID</dt>
              <dd>{{ current }}</dd>
              <dt>启动时间</dt>
              <dd>{{ status.running_since_unix ? date(status.running_since_unix) : '—' }}</dd>
              <dt>重试次数</dt>
              <dd>{{ status.retries }}</dd>
              <dt>自动重连</dt>
              <dd>{{ rule.auto_reconnect === false ? '关闭' : '开启' }}</dd>
              <dt>自动启动</dt>
              <dd>{{ rule.auto_start ? '开启' : '关闭' }}</dd>
            </dl>
          </template>
          <template v-else>
            <dl>
              <dt>主机 ID</dt>
              <dd>{{ current }}</dd>
              <dt>地址</dt>
              <dd>{{ address({ host: host.host, port: host.port || 22 }) }}</dd>
              <dt>用户名</dt>
              <dd>{{ host.username }}</dd>
              <dt>认证方式</dt>
              <dd>{{ host.auth === 'password' ? '密码' : '公钥' }}</dd>
              <dt>主机指纹</dt>
              <dd>
                <code>{{ host.host_key_sha256 || '未配置，将拒绝连接' }}</code>
              </dd>
            </dl>
            <h3>关联隧道 · {{ related.length }}</h3>
            <button
              v-for="[id, r] in related"
              :key="id"
              class="link"
              @click="showRelated(id)"
            >
              {{ r.name || id }}
            </button>
          </template>
          <small v-if="locked && desktop.editable"
            >停止{{ tunnels ? '' : '关联' }}隧道后可编辑配置。</small
          >
        </section>
      </div>
    </template>
  </main>
  <ConfigEditor
    v-if="draft"
    :draft="draft"
    :busy="busy"
    :failure="offline || failure"
    @close="closeEditor"
    @save="save"
  />
</template>
