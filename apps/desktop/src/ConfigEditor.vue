<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { X } from 'lucide-vue-next'
import { modes, type Config, type Draft, type Profile, type Rule } from './model'

const props = defineProps<{ draft: Draft; busy: boolean; failure: string }>()
const emit = defineEmits<{ close: []; save: [doc: Config, id: string] }>()
const { doc, id: original, kind, remove } = props.draft
const server = kind === 'servers'
const entity = server ? '主机' : '隧道'
const dialog = ref<HTMLDialogElement>()
onMounted(() => dialog.value?.showModal())
onBeforeUnmount(() => dialog.value?.close())
const id = ref(original)
const host = ref<Profile>({
  host: '',
  username: '',
  auth: 'password',
  ...(server && original ? doc.servers[original] : {}),
})
host.value.port ??= 22
host.value.connect_timeout_secs ??= 15
host.value.keepalive_interval_secs ??= 30
const rule = ref<Rule>({
  server: Object.keys(doc.servers)[0] || '',
  type: 'local_tcp',
  listen: { port: 1080 },
  ...(!server && original ? doc.tunnels[original] : {}),
})
rule.value.listen.host ??= '127.0.0.1'
rule.value.enabled ??= true
rule.value.auto_reconnect ??= true
rule.value.auto_start ??= false
const target = ref(rule.value.destination || { host: '', port: 80 })
const name = ref(doc[kind][original]?.name || '')
const socks = computed(() => rule.value.type.endsWith('socks5'))
const remote = computed(() => rule.value.type.startsWith('remote'))
const error = ref('')
const valid = /^[a-zA-Z0-9_-][a-zA-Z0-9_.-]{0,63}$/
function submit() {
  const key = id.value
  error.value = ''
  if (!valid.test(key)) return (error.value = 'ID 只允许字母、数字、下划线、短横线和非开头的点。')
  if (!original && Object.hasOwn(doc[kind], key)) return (error.value = '该 ID 已存在。')
  const next = { ...doc }
  if (remove) {
    if (server) next.servers = { ...doc.servers }
    else next.tunnels = { ...doc.tunnels }
    delete next[kind][key]
  } else if (server) {
    const value = { ...host.value, name: name.value || undefined }
    if (value.auth === 'password') {
      delete value.private_key_file
      delete value.passphrase_secret_ref
      if (!valid.test(value.password_secret_ref || '')) return (error.value = '请填写有效的凭据引用。')
    } else {
      delete value.password_secret_ref
      if (!value.passphrase_secret_ref) delete value.passphrase_secret_ref
      if (value.passphrase_secret_ref && !valid.test(value.passphrase_secret_ref))
        return (error.value = '请检查口令凭据引用。')
    }
    if (!/^SHA256:[A-Za-z0-9+/]{43}$/.test(value.host_key_sha256 || ''))
      return (error.value = '请核对 SHA256 指纹，前缀后需要 43 个字符。')
    next.servers = { ...doc.servers, [key]: value }
  } else {
    const value = {
      ...rule.value,
      name: name.value || undefined,
      destination: socks.value ? undefined : target.value,
    }
    if (socks.value && !/^(127(\.\d{1,3}){3}|::1|0:0:0:0:0:0:0:1)$/.test(value.listen.host || ''))
      return (error.value = 'SOCKS5 仅允许回环地址，如 127.0.0.1 或 ::1。')
    if (!value.auto_reconnect || typeof value.max_retries !== 'number') delete value.max_retries
    next.tunnels = { ...doc.tunnels, [key]: value }
  }
  emit('save', next, key)
}
</script>

<template>
  <dialog ref="dialog" aria-labelledby="edit-title" @cancel.prevent="!busy && emit('close')">
    <form @submit.prevent="submit">
      <div class="bar">
        <h2 id="edit-title">
          {{ remove ? '删除' : original ? '编辑' : server ? '添加' : '新建' }}{{ entity }}
        </h2>
        <button class="icon" type="button" :disabled="busy" aria-label="关闭" @click="emit('close')">
          <X />
        </button>
      </div>
      <p v-if="remove">确定要删除{{ entity }}「{{ name || id }}」吗？删除后无法恢复。</p>
      <div v-else class="fields">
        <label
          >{{ entity }} ID<input
            v-model.trim="id"
            maxlength="64"
            :disabled="!!original"
            required
            :placeholder="server ? 'prod' : 'web-proxy'"
        /></label>
        <label>显示名称<input v-model.trim="name" maxlength="64" placeholder="默认使用 ID" /></label>
        <template v-if="server">
          <label
            >主机地址<input v-model.trim="host.host" required placeholder="ssh.example.com"
          /></label>
          <label
            >SSH 端口<input v-model.number="host.port" type="number" min="1" max="65535" required
          /></label>
          <label>用户名<input v-model.trim="host.username" required autocomplete="off" /></label>
          <label
            >认证方式<select v-model="host.auth">
              <option value="password">密码</option>
              <option value="publickey">公钥</option>
            </select></label
          >
          <label class="full"
            >主机指纹<input v-model.trim="host.host_key_sha256" required placeholder="SHA256:…"
          /></label>
          <small class="full">请先通过可信渠道核对服务器公钥指纹。连接时将严格匹配。</small>
          <label v-if="host.auth === 'password'" class="full"
            >密码凭据引用<input
              v-model.trim="host.password_secret_ref"
              required
              autocomplete="off"
              placeholder="如 prod.password，切勿填写密码"
          /></label>
          <template v-else>
            <label
              >私钥文件路径<input v-model.trim="host.private_key_file" required placeholder="绝对路径"
            /></label>
            <label
              >口令凭据引用<input
                v-model.trim="host.passphrase_secret_ref"
                placeholder="未加密可留空"
                autocomplete="off"
            /></label>
          </template>
          <small class="full">只填写后台服务已配置的凭据名称。引用会保存在配置文件中。</small>
          <label
            >连接超时（秒）<input
              v-model.number="host.connect_timeout_secs"
              required
              type="number"
              min="1"
              max="300"
          /></label>
          <label
            >保活间隔（秒）<input
              v-model.number="host.keepalive_interval_secs"
              required
              type="number"
              min="1"
              max="3600"
          /></label>
        </template>
        <template v-else>
          <label
            >隧道类型<select v-model="rule.type">
              <option v-for="(text, key) in modes" :key="key" :value="key">{{ text }}</option>
            </select></label
          >
          <label
            >SSH 主机<select v-model="rule.server" required>
              <option v-for="(s, key) in doc.servers" :key="key" :value="key">
                {{ s.name || key }} · {{ s.host }}
              </option>
            </select></label
          >
          <label
            >{{ remote ? '远端' : '本地' }}监听地址<input v-model.trim="rule.listen.host" required
          /></label>
          <label
            >监听端口<input v-model.number="rule.listen.port" type="number" min="1" max="65535" required
          /></label>
          <template v-if="!socks">
            <label
              >{{ remote ? '本地' : '远端' }}目标地址<input
                v-model.trim="target.host"
                placeholder="127.0.0.1"
                required
            /></label>
            <label
              >目标端口<input v-model.number="target.port" type="number" min="1" max="65535" required
            /></label>
          </template>
          <small class="full" v-else>{{
            remote
              ? '远端接入，本地解析 SOCKS5 请求，目标由 SSH 服务端连接。'
              : '本地接入，目标由 SSH 服务端按 SOCKS5 请求连接。'
          }}</small>
          <label class="check"><input v-model="rule.enabled" type="checkbox" />启用隧道</label>
          <label class="check"
            ><input
              v-model="rule.auto_start"
              type="checkbox"
              :disabled="!rule.enabled"
            />服务启动时自动连接</label
          >
          <label class="check"
            ><input v-model="rule.auto_reconnect" type="checkbox" />断线自动重连</label
          >
          <label v-if="rule.auto_reconnect"
            >最大重试次数<input
              v-model.number="rule.max_retries"
              type="number"
              min="0"
              max="4294967295"
              placeholder="无限制"
          /></label>
        </template>
      </div>
      <p v-if="error || failure" role="alert">{{ error || failure }}</p>
      <footer>
        <button type="button" :disabled="busy" @click="emit('close')">取消</button
        ><button :class="remove ? 'danger' : 'primary'" :disabled="busy">
          {{ remove ? '确认删除' : '保存' + entity }}
        </button>
      </footer>
    </form>
  </dialog>
</template>
