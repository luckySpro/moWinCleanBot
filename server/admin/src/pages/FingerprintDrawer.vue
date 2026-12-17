<script setup lang="ts">
import { onMounted, reactive, ref } from 'vue'
import { api, qs } from '../api'
import { KSTATUS, STEP, VERDICT, run, time } from '../util'

const props = defineProps<{ fp: string }>()
const emit = defineEmits<{ close: [] }>()
const d = ref<any>(null)
const steps = Object.keys(STEP)
const form = reactive({ verdict: 'pup', confidence: 0.9, explain_zh: '', steps: [] as string[], status: 'cache', note: '' })

async function load() {
  d.value = await api.get(`/fingerprints/detail${qs({ fp: props.fp })}`)
  const k = d.value.knowledge
  if (k && k.verdict !== 'unknown') {
    Object.assign(form, { verdict: k.verdict, confidence: k.confidence, explain_zh: k.explain_zh, steps: [...k.steps], status: k.status === 'provisional' ? 'provisional' : 'cache', note: k.note })
  }
}
onMounted(load)

async function save() {
  if (await run(api.post('/fingerprints/judge', { fingerprint: props.fp, ...form, confidence: Number(form.confidence) }), '判定已保存，所有设备查询即时生效')) load()
}
async function retire() {
  const reason = prompt('下线原因（会提示已执行的客户端撤销）')
  if (reason && (await run(api.post('/fingerprints/retire', { fingerprint: props.fp, reason }), '已下线'))) load()
}
async function toRule() {
  const r = await run(api.post('/fingerprints/to-rule', { fp: props.fp }))
  if (r) { location.hash = `#/rules?edit=${r.id}` }
}
function toggle(s: string) {
  const i = form.steps.indexOf(s)
  if (i >= 0) form.steps.splice(i, 1)
  else form.steps.push(s)
}
</script>

<template>
  <div class="drawer-mask" @click="emit('close')" />
  <aside class="drawer" role="dialog" aria-label="指纹详情" @keydown.esc="emit('close')">
    <div class="row"><h2 style="margin:0">指纹详情</h2><span class="spacer" /><button class="ghost" @click="emit('close')">关闭</button></div>
    <template v-if="d">
      <div class="card">
        <p class="mono">{{ d.fingerprint }}</p>
        <div class="grid2">
          <div><span class="muted">名称</span><br />{{ d.features.name }}</div>
          <div><span class="muted">类型</span><br />{{ d.features.kind }}</div>
          <div><span class="muted">签名</span><br />{{ d.features.signer ?? '—' }}（{{ d.features.signature_state }}）</div>
          <div><span class="muted">产品</span><br />{{ d.features.product ?? '—' }}</div>
          <div><span class="muted">位置</span><br /><span class="mono">{{ d.features.location }}</span></div>
          <div><span class="muted">文件</span><br /><span class="mono">{{ d.features.path ?? '—' }}</span></div>
          <div v-if="d.features.command_line"><span class="muted">命令行</span><br /><span class="mono">{{ d.features.command_line }}</span></div>
          <div><span class="muted">设备数</span><br />{{ d.device_count }}（{{ time(d.first_seen) }} 起）</div>
        </div>
        <p v-if="Object.keys(d.features.extra ?? {}).length" class="mono muted">{{ JSON.stringify(d.features.extra) }}</p>
      </div>
      <div v-if="d.knowledge" class="card">
        <div class="row"><h3 style="margin:0">当前判定</h3>
          <span class="badge" :class="`b-${d.knowledge.verdict}`">{{ VERDICT[d.knowledge.verdict] }}</span>
          <span class="badge" :class="`b-${d.knowledge.status}`">{{ KSTATUS[d.knowledge.status] }}</span>
          <span class="muted">来源 {{ d.knowledge.origin }} · {{ time(d.knowledge.updated_at) }}</span></div>
        <p>{{ d.knowledge.explain_zh }}</p>
        <p v-if="d.knowledge.retired_reason" class="notice err">{{ d.knowledge.retired_reason }}</p>
        <h3>落到条目上的动作（服务端生成并经安全策略过滤）</h3>
        <pre class="mono">{{ JSON.stringify(d.plan_preview, null, 1) }}</pre>
        <div class="row">
          <button v-if="d.knowledge.status !== 'retired'" class="danger" @click="retire">下线判定</button>
          <button v-if="['cache', 'provisional'].includes(d.knowledge.status)" @click="toRule">生成规则草稿</button>
        </div>
      </div>
      <div class="card">
        <h3>执行反馈</h3>
        <table v-if="d.feedback.length"><thead><tr><th>来源</th><th>结果</th><th>设备数</th></tr></thead>
          <tbody><tr v-for="f in d.feedback" :key="f.source + f.outcome"><td class="mono">{{ f.source }}</td><td>{{ f.outcome }}</td><td>{{ f.devices }}</td></tr></tbody></table>
        <p v-else class="muted">还没有设备反馈</p>
      </div>
      <form class="card stack" @submit.prevent="save">
        <h3 style="margin:0">人工判定</h3>
        <div class="grid3">
          <label class="field">判定<select v-model="form.verdict"><option v-for="v in ['malicious', 'pup', 'suspicious', 'benign']" :key="v" :value="v">{{ VERDICT[v] }}</option></select></label>
          <label class="field">置信度<input v-model.number="form.confidence" type="number" min="0" max="1" step="0.05" /></label>
          <label class="field">生效方式<select v-model="form.status"><option value="cache">判定缓存</option><option value="provisional">临时规则（长期有效）</option></select></label>
        </div>
        <label class="field">给用户看的说明<textarea v-model="form.explain_zh" rows="2" required /></label>
        <div><span class="muted">处置步骤（只作用于该条目本身；低于 0.7 或「可疑」只保留禁用）</span>
          <div class="chips" style="margin-top:6px">
            <button v-for="s in steps" :key="s" type="button" class="small" :aria-pressed="form.steps.includes(s)" :class="{ primary: form.steps.includes(s) }" @click="toggle(s)">{{ STEP[s] }}</button>
          </div>
        </div>
        <label class="field">内部备注<input v-model="form.note" /></label>
        <div><button class="primary">保存判定</button></div>
      </form>
    </template>
  </aside>
</template>

<style scoped>
pre { white-space: pre-wrap; margin: 0 0 10px; }
.card p { margin: 6px 0; }
</style>
