<script setup lang="ts">
import { onMounted, reactive, ref, watch } from 'vue'
import { api, qs } from '../api'
import { RSTATUS, STEP, VERDICT, run, time } from '../util'

const props = defineProps<{ me: any }>()
const q = reactive({ status: '', q: '' })
const items = ref<any[]>([])
const meta = ref<any>(null)
const apps = ref<any[]>([])
const editing = ref<any>(null)
const isNew = ref(false)

async function load() { items.value = (await api.get(`/rules${qs(q)}`)).items }
onMounted(async () => {
  meta.value = await api.get('/meta')
  apps.value = (await api.get('/apps')).items
  await load()
  const m = location.hash.match(/edit=([^&]+)/)
  if (m) { const r = items.value.find((x) => x.id === decodeURIComponent(m[1])); if (r) edit(r) }
})
watch(() => q.status, load)

const lines = (a?: string[]) => (a ?? []).join('\n')
const split = (s: string) => s.split('\n').map((x) => x.trim()).filter(Boolean)

function blank() {
  return { id: 'R-', name: '', reason_zh: '', verdict: 'pup', confidence: 0.9, kinds: [] as string[], signer: '', target: '', location: '', sha256: '',
    name_regex: '', command_line_contains: '', extra: '', steps: [] as string[], app_id: '', note: '', status: 'draft', tags: '', checked: '' }
}
function edit(r: any) {
  const m = r.rule.match
  editing.value = {
    id: r.id, name: r.rule.name, reason_zh: r.rule.reason_zh, verdict: r.rule.verdict, confidence: r.rule.confidence,
    kinds: [...(m.kinds ?? [])], signer: lines(m.signer), target: lines(m.target), location: lines(m.location), sha256: lines(m.sha256),
    name_regex: m.name_regex ?? '', command_line_contains: lines(m.command_line_contains),
    extra: Object.entries(m.extra ?? {}).map(([k, v]) => `${k} = ${v}`).join('\n'),
    steps: [...r.steps], app_id: r.app_id ?? '', note: r.note, status: r.status, executed: r.executed, undone: r.undone,
    retired_reason: r.retired_reason,
    tags: (r.rule.tags ?? []).join(' '), checked: r.rule.checked == null ? '' : String(r.rule.checked),
  }
  isNew.value = false
}
function create() { editing.value = blank(); isNew.value = true }

function body() {
  const e = editing.value
  const extra: Record<string, string> = {}
  for (const l of split(e.extra)) { const i = l.indexOf('='); if (i > 0) extra[l.slice(0, i).trim()] = l.slice(i + 1).trim() }
  return {
    rule: { tags: e.tags.split(/[\s,，]+/).filter(Boolean), checked: e.checked === '' ? null : e.checked === 'true',
      id: e.id.trim(), name: e.name, reason_zh: e.reason_zh, verdict: e.verdict, confidence: Number(e.confidence),
      match: { kinds: e.kinds, signer: split(e.signer), target: split(e.target), location: split(e.location), sha256: split(e.sha256),
        name_regex: e.name_regex.trim() || null, command_line_contains: split(e.command_line_contains), extra } },
    steps: e.steps, app_id: e.app_id || null, note: e.note,
  }
}
async function save() {
  const e = editing.value
  const ok = isNew.value ? await run(api.post('/rules', body()), '已保存为草稿') : await run(api.put(`/rules/${e.id}`, body()), e.status === 'published' || e.status === 'gray' ? '已保存；已上线的规则修改后回到待审核' : '已保存')
  if (ok) { editing.value = null; load() }
}
async function move(id: string, to: string) {
  let reason = ''
  if (to === 'retired') { reason = prompt('下线原因') ?? ''; if (!reason) return }
  const r = await run(api.post(`/rules/${id}/transition`, { to, reason }))
  if (r) { editing.value = null; load() }
}
async function remove(id: string) {
  if (confirm(`删除规则 ${id}？`) && (await run(api.del(`/rules/${id}`), '已删除'))) { editing.value = null; load() }
}
const next: Record<string, { to: string; label: string; cls?: string }[]> = {
  draft: [{ to: 'review', label: '提交审核' }],
  review: [{ to: 'draft', label: '退回草稿' }, { to: 'gray', label: '灰度发布' }, { to: 'published', label: '直接发布', cls: 'primary' }],
  gray: [{ to: 'published', label: '转全量', cls: 'primary' }, { to: 'review', label: '撤回审核' }, { to: 'retired', label: '下线', cls: 'danger' }],
  published: [{ to: 'retired', label: '下线', cls: 'danger' }],
  retired: [{ to: 'review', label: '重新审核' }],
}
function toggle(list: string[], s: string) { const i = list.indexOf(s); if (i >= 0) list.splice(i, 1); else list.push(s) }
</script>

<template>
  <div class="stack">
    <div class="row">
      <div class="tabs">
        <button :aria-pressed="q.status === ''" @click="q.status = ''">全部</button>
        <button v-for="(v, k) in RSTATUS" :key="k" :aria-pressed="q.status === k" @click="q.status = k">{{ v }}</button>
      </div>
      <input v-model="q.q" placeholder="搜索 ID 或内容" @keyup.enter="load" />
      <span class="spacer" />
      <button class="primary" @click="create">新建规则</button>
    </div>
    <p class="muted" style="margin:0">流程：草稿 → 审核 → 灰度（只下发给「设置」中比例的设备）→ 全量。灰度或发布、下线时自动重新签名发布规则包；撤销率超过阈值的规则会被自动下线。</p>
    <div class="card table-wrap">
      <table>
        <thead><tr><th>ID</th><th>名称</th><th>判定</th><th>步骤</th><th>状态</th><th>执行 / 撤销</th><th>来源</th><th>更新</th></tr></thead>
        <tbody>
          <tr v-for="r in items" :key="r.id" class="click" @click="edit(r)">
            <td class="mono">{{ r.id }}</td>
            <td><b>{{ r.rule.name }}</b><div class="muted">{{ r.rule.reason_zh }}</div></td>
            <td><span class="badge" :class="`b-${r.rule.verdict}`">{{ VERDICT[r.rule.verdict] }}</span></td>
            <td>{{ r.steps.map((s: string) => STEP[s] ?? s).join('、') }}</td>
            <td><span class="badge" :class="`b-${r.status}`">{{ RSTATUS[r.status] }}</span></td>
            <td>{{ r.executed }} / <span :class="{ danger: r.undone }">{{ r.undone }}</span></td>
            <td>{{ r.origin === 'import' ? '内置' : r.origin === 'pipeline' ? '共享经验' : '人工' }}</td>
            <td>{{ time(r.updated_at) }}</td>
          </tr>
        </tbody>
      </table>
      <div v-if="!items.length" class="empty">没有规则</div>
    </div>

    <template v-if="editing && meta">
      <div class="drawer-mask" @click="editing = null" />
      <aside class="drawer" role="dialog" aria-label="编辑规则">
        <div class="row"><h2 style="margin:0">{{ isNew ? '新建规则' : editing.id }}</h2>
          <span v-if="!isNew" class="badge" :class="`b-${editing.status}`">{{ RSTATUS[editing.status] }}</span>
          <span class="spacer" /><button class="ghost" @click="editing = null">关闭</button></div>
        <p v-if="editing.retired_reason" class="notice err">{{ editing.retired_reason }}</p>
        <div v-if="!isNew" class="row">
          <button v-for="n in next[editing.status]" :key="n.to" :class="n.cls" :disabled="n.to === 'published' && editing.status === 'review' && props.me.role !== 'admin'" @click="move(editing.id, n.to)">{{ n.label }}</button>
          <button v-if="['draft', 'review'].includes(editing.status)" class="danger" @click="remove(editing.id)">删除</button>
          <span class="muted">执行 {{ editing.executed }} 台 · 撤销 {{ editing.undone }} 台</span>
        </div>
        <form class="stack" @submit.prevent="save">
          <div class="grid3">
            <label class="field">规则 ID<input v-model="editing.id" :disabled="!isNew" required /></label>
            <label class="field">判定<select v-model="editing.verdict"><option v-for="v in ['malicious', 'pup', 'suspicious', 'tweak', 'benign']" :key="v" :value="v">{{ VERDICT[v] }}</option></select></label>
            <label class="field">置信度<input v-model.number="editing.confidence" type="number" min="0" max="1" step="0.05" /></label>
          </div>
          <label class="field">名称<input v-model="editing.name" required /></label>
          <label class="field">给用户看的原因<textarea v-model="editing.reason_zh" rows="2" required /></label>
          <div><span class="muted">条目类型（必选）</span>
            <div class="chips" style="margin-top:6px">
              <button v-for="k in meta.kinds" :key="k.id" type="button" class="small" :class="{ primary: editing.kinds.includes(k.id) }" :aria-pressed="editing.kinds.includes(k.id)" @click="toggle(editing.kinds, k.id)">{{ k.id }}</button>
            </div>
          </div>
          <div class="grid2">
            <label class="field">签名者（每行一个；@unsigned / @invalid / @untrusted）<textarea v-model="editing.signer" rows="2" /></label>
            <label class="field">目标文件通配（规范化路径，如 %APPDATA%\**\x.exe）<textarea v-model="editing.target" rows="2" /></label>
            <label class="field">位置通配（注册表值、任务路径）<textarea v-model="editing.location" rows="2" /></label>
            <label class="field">SHA-256（每行一个）<textarea v-model="editing.sha256" rows="2" /></label>
            <label class="field">名称正则<input v-model="editing.name_regex" /></label>
            <label class="field">命令行包含（每行一个）<textarea v-model="editing.command_line_contains" rows="2" /></label>
          </div>
          <label class="field">额外字段正则（每行 key = 正则，如 trigger = ^every_\d+m$）<textarea v-model="editing.extra" rows="2" /></label>
          <div><span class="muted">处置步骤（只作用于命中的条目本身）</span>
            <div class="chips" style="margin-top:6px">
              <button v-for="s in meta.steps" :key="s" type="button" class="small" :class="{ primary: editing.steps.includes(s) }" :aria-pressed="editing.steps.includes(s)" @click="toggle(editing.steps, s)">{{ STEP[s] }}</button>
            </div>
          </div>
          <div class="grid2">
            <label class="field">默认勾选<select v-model="editing.checked"><option value="">按判定（只有恶意项勾选）</option><option value="true">勾选</option><option value="false">不勾选</option></select></label>
            <label class="field">标签（空格分隔；conflict 会在客户端顶部提示，recommended / optional 是优化档位）<input v-model="editing.tags" /></label>
            <label class="field">所属应用<select v-model="editing.app_id"><option value="">无</option><option v-for="a in apps" :key="a.id" :value="a.id">{{ a.name }}</option></select></label>
            <label class="field">内部备注<input v-model="editing.note" /></label>
          </div>
          <div class="row"><button class="primary">保存</button><span class="muted">保存时会编译校验；匹配条件过宽会被拒绝。</span></div>
        </form>
      </aside>
    </template>
  </div>
</template>

<style scoped>
.danger { color: var(--danger); font-weight: 600; }
</style>
