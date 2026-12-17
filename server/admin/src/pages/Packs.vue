<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api } from '../api'
import { run, time } from '../util'

const props = defineProps<{ me: any }>()
const data = ref<any>(null)
const note = ref('')
async function load() { data.value = await api.get('/rulepacks') }
onMounted(load)
async function publish() {
  const r = await run(api.post('/rulepacks/publish', { note: note.value }))
  if (r) { note.value = ''; load() }
}
</script>

<template>
  <div v-if="data" class="stack">
    <div class="card">
      <h2>发布规则包</h2>
      <p class="muted">每次发布生成两个签名包：<b>稳定包</b>只含已发布规则；<b>灰度包</b>再加上灰度中的规则，只下发给 {{ data.gray_percent }}% 的设备（按设备 ID 固定分桶）。规则灰度、发布、下线和名单变化时会自动发布，这里用于手动重新发布。</p>
      <div v-if="props.me.role === 'admin'" class="row"><input v-model="note" placeholder="发布说明" style="flex:1" /><button class="primary" @click="publish">立即发布</button></div>
    </div>
    <div class="card table-wrap">
      <table>
        <thead><tr><th>版本</th><th>通道</th><th>规则数</th><th>说明</th><th>发布人</th><th>时间</th><th /></tr></thead>
        <tbody><tr v-for="p in data.items" :key="p.version + p.channel">
          <td class="mono">{{ p.version }}</td>
          <td><span class="badge" :class="p.channel === 'gray' ? 'b-gray' : 'b-published'">{{ p.channel === 'gray' ? '灰度' : '稳定' }}</span></td>
          <td>{{ p.rule_count }}</td><td>{{ p.note }}</td><td>{{ p.created_by }}</td><td>{{ time(p.created_at) }}</td>
          <td><a :href="`/admin/api/rulepacks/${p.channel}/${p.version}`">下载</a></td>
        </tr></tbody>
      </table>
    </div>
  </div>
</template>
