<script setup lang="ts">
import { onMounted, reactive, ref } from 'vue'
import { api } from '../api'
import { run, time } from '../util'

const props = defineProps<{ me: any }>()
const s = ref<any>(null)
const t = ref<any>(null)
const admins = ref<any[]>([])
const audit = ref<any[]>([])
const na = reactive({ username: '', password: '', role: 'reviewer' })
const pw = reactive({ old: '', new: '' })
const report = ref<any>(null)

const FIELDS: [string, string, string][] = [
  ['trial_free', '新设备免费 AI 分析次数', '次'],
  ['free_recheck_days', '同一指纹复查免费期', '天'],
  ['fair_use_daily', '订阅每日公平使用上限', '个指纹'],
  ['cache_days', 'AI 判定缓存有效期', '天'],
  ['gray_percent', '灰度规则包覆盖设备', '%'],
  ['gray_promote_hours', '灰度无异常后转全量', '小时'],
  ['provisional_min_devices', '临时规则：执行成功设备数', '台'],
  ['provisional_quiet_hours', '临时规则：执行后无撤销时长', '小时'],
  ['formal_min_devices', '候选正式规则：设备数', '台'],
  ['retire_undo_rate', '撤销率超过即自动下线', '0–1'],
  ['retire_min_samples', '计算撤销率的最少设备数', '台'],
  ['device_rate_per_min', '每台设备每分钟请求上限', '次'],
  ['ai_timeout_secs', '单次 AI 分析超时', '秒'],
  ['daily_hour_utc', '每日流水线运行时间（UTC 小时）', '时'],
]

async function load() {
  s.value = await api.get('/settings')
  t.value = { ...s.value.tunables }
  if (props.me.role === 'admin') admins.value = (await api.get('/admins')).items
  audit.value = (await api.get('/audit')).items
}
onMounted(load)
async function save() {
  const body = Object.fromEntries(Object.entries(t.value).map(([k, v]) => [k, Number(v)]))
  if (await run(api.put('/settings', body), '已保存，立即生效')) load()
}
function reset() { t.value = { ...s.value.defaults } }
async function addAdmin() {
  if (await run(api.post('/admins', na), '已创建')) { na.username = ''; na.password = ''; load() }
}
async function toggleAdmin(a: any) {
  if (await run(api.post(`/admins/${a.id}/disable`, { disabled: !a.disabled }), a.disabled ? '已启用' : '已停用')) load()
}
async function changePw() {
  if (await run(api.post('/me/password', pw), '密码已修改')) { pw.old = ''; pw.new = '' }
}
async function runPipeline(daily: boolean) {
  report.value = await run(api.post('/pipeline/run', { daily }), '流水线已运行')
  load()
}
</script>

<template>
  <div v-if="s" class="stack">
    <div class="card">
      <h2>部署信息</h2>
      <p class="muted">以下来自服务器环境变量（含密钥，不在后台修改）。修改后重启服务生效，说明见 server/README.md。</p>
      <div class="grid2">
        <div><span class="muted">对外地址</span><br /><span class="mono">{{ s.deployment.public_url }}</span></div>
        <div><span class="muted">AI 提供方</span><br />{{ s.deployment.ai_provider }}</div>
        <div><span class="muted">签名密钥</span><br />{{ s.deployment.signing_key }}</div>
        <div><span class="muted">公钥（{{ s.deployment.key_id }}）</span><br /><span class="mono">{{ s.deployment.pubkey }}</span></div>
        <div><span class="muted">支付渠道</span><br />微信支付 {{ s.deployment.wechat ? '已配置' : '未配置' }} · 支付宝 {{ s.deployment.alipay ? '已配置' : '未配置' }} · Stripe {{ s.deployment.stripe ? '已配置' : '未配置' }}</div>
        <div><span class="muted">支付回调地址（填到商户平台）</span><br /><span class="mono">{{ s.deployment.notify_urls.wechat }}<br />{{ s.deployment.notify_urls.alipay }}<br />{{ s.deployment.notify_urls.stripe }}</span></div>
      </div>
    </div>
    <form class="card" @submit.prevent="save">
      <div class="row"><h2 style="margin:0">运行参数</h2><span class="spacer" /><button type="button" class="ghost" @click="reset">恢复默认</button><button class="primary" :disabled="props.me.role !== 'admin'">保存</button></div>
      <div class="grid3" style="margin-top:12px">
        <label v-for="[k, label, unit] in FIELDS" :key="k" class="field">{{ label }}（{{ unit }}）
          <input v-model="t[k]" type="number" :step="k === 'retire_undo_rate' ? 0.01 : 1" />
          <span v-if="t[k] != s.defaults[k]" class="muted" style="font-size:12px">默认 {{ s.defaults[k] }}</span>
        </label>
      </div>
    </form>
    <div v-if="props.me.role === 'admin'" class="card">
      <h2>回流流水线</h2>
      <p class="muted">每小时自动检查撤销率与临时规则，每天定时生成候选正式规则、灰度转全量。</p>
      <div class="row"><button @click="runPipeline(false)">运行每小时检查</button><button @click="runPipeline(true)">运行每日流水线</button></div>
      <pre v-if="report" class="mono">{{ JSON.stringify(report, null, 1) }}</pre>
    </div>
    <div v-if="props.me.role === 'admin'" class="card">
      <h2>管理员</h2>
      <table><tbody><tr v-for="a in admins" :key="a.id"><td><b>{{ a.username }}</b></td><td>{{ a.role === 'admin' ? '管理员' : '审核员（可判定、提交与灰度，不能发布与发放额度）' }}</td><td>{{ time(a.created_at) }}</td>
        <td><button v-if="a.id !== props.me.id" class="small" :class="{ danger: !a.disabled }" @click="toggleAdmin(a)">{{ a.disabled ? '启用' : '停用' }}</button></td></tr></tbody></table>
      <form class="row" style="margin-top:10px" @submit.prevent="addAdmin">
        <input v-model="na.username" placeholder="用户名" required /><input v-model="na.password" type="password" placeholder="密码（至少 10 位）" required autocomplete="new-password" />
        <select v-model="na.role"><option value="reviewer">审核员</option><option value="admin">管理员</option></select><button>新增</button>
      </form>
    </div>
    <form class="card row" @submit.prevent="changePw">
      <h2 style="margin:0">修改我的密码</h2>
      <input v-model="pw.old" type="password" placeholder="原密码" autocomplete="current-password" required />
      <input v-model="pw.new" type="password" placeholder="新密码（至少 10 位）" autocomplete="new-password" required />
      <button>修改</button>
    </form>
    <div class="card table-wrap">
      <h2>审计日志</h2>
      <table><thead><tr><th>时间</th><th>操作人</th><th>操作</th><th>对象</th><th>详情</th></tr></thead>
        <tbody><tr v-for="a in audit" :key="a.id"><td>{{ time(a.created_at) }}</td><td>{{ a.admin }}</td><td>{{ a.action }}</td><td class="mono">{{ a.target }}</td><td class="mono">{{ a.detail }}</td></tr></tbody></table>
    </div>
  </div>
</template>

<style scoped>
pre { white-space: pre-wrap; }
</style>
