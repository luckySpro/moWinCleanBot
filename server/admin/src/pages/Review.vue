<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api } from '../api'
import { RSTATUS, STEP, ago, run } from '../util'
import FingerprintDrawer from './FingerprintDrawer.vue'

const props = defineProps<{ me: any }>()
const data = ref<any>(null)
const open = ref('')
async function load() { data.value = await api.get('/review') }
onMounted(load)
async function move(id: string, to: string) {
  if (await run(api.post(`/rules/${id}/transition`, { to }), to === 'draft' ? '已退回草稿' : to === 'gray' ? '已进入灰度，灰度包已发布' : '已发布')) load()
}
</script>

<template>
  <div v-if="data" class="stack">
    <div class="card">
      <h2>待人工判定的指纹 <span class="badge">{{ data.fingerprints.length }}</span></h2>
      <p class="muted">AI 判不了或没有配置 AI 的条目。判定后会立即进入共享知识库，其他设备查询直接命中。</p>
      <div class="table-wrap"><table>
        <thead><tr><th>名称</th><th>类型</th><th>签名者</th><th>路径</th><th>设备数</th><th>最近</th></tr></thead>
        <tbody>
          <tr v-for="f in data.fingerprints" :key="f.fingerprint" class="click" @click="open = f.fingerprint">
            <td><b>{{ f.name }}</b></td><td>{{ f.kind }}</td><td>{{ f.signer ?? '无签名' }}</td><td class="mono">{{ f.path }}</td><td>{{ f.device_count }}</td><td>{{ ago(f.last_seen) }}</td>
          </tr>
        </tbody>
      </table></div>
      <div v-if="!data.fingerprints.length" class="empty">没有待判定的指纹</div>
    </div>
    <div class="card">
      <h2>待审核的规则 <span class="badge">{{ data.rules.length }}</span></h2>
      <p class="muted">每日流水线根据 20 台以上设备的共享经验生成的候选规则，以及人工提交审核的规则。建议先灰度。</p>
      <div v-for="r in data.rules" :key="r.id" class="card rule">
        <div class="row"><b class="mono">{{ r.id }}</b><span class="badge" :class="`b-${r.status}`">{{ RSTATUS[r.status] }}</span><b>{{ r.rule.name }}</b><span class="spacer" />
          <button class="small" @click="move(r.id, 'draft')">退回</button>
          <button class="small" @click="move(r.id, 'gray')">灰度发布</button>
          <button v-if="props.me.role === 'admin'" class="small primary" @click="move(r.id, 'published')">直接发布</button>
        </div>
        <p>{{ r.rule.reason_zh }}</p>
        <p class="muted">步骤：{{ r.steps.map((s: string) => STEP[s] ?? s).join('、') || '无' }} · 置信度 {{ r.rule.confidence }} · {{ r.note }}</p>
        <pre class="mono">{{ JSON.stringify(r.rule.match, null, 1) }}</pre>
      </div>
      <div v-if="!data.rules.length" class="empty">没有待审核的规则</div>
    </div>
    <FingerprintDrawer v-if="open" :fp="open" @close="open = ''; load()" />
  </div>
</template>

<style scoped>
.rule { margin-top: 10px; background: var(--inset); }
.rule p { margin: 6px 0; }
pre { margin: 0; white-space: pre-wrap; }
</style>
