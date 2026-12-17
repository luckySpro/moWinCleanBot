<script setup lang="ts">
import { onMounted, reactive, ref, watch } from 'vue'
import { api, qs } from '../api'
import { JOB, time } from '../util'
import Pager from './Pager.vue'

const q = reactive({ status: '', page: 0 })
const data = ref<any>({ items: [], total: 0 })
async function load() { data.value = await api.get(`/jobs${qs(q)}`) }
onMounted(load)
watch(() => [q.status, q.page], load)
</script>

<template>
  <div class="stack">
    <div class="tabs">
      <button :aria-pressed="q.status === ''" @click="q.status = ''">全部</button>
      <button v-for="(v, k) in JOB" :key="k" :aria-pressed="q.status === k" @click="q.status = k; q.page = 0">{{ v }}</button>
    </div>
    <div class="card table-wrap">
      <table>
        <thead><tr><th>任务</th><th>设备</th><th>条目</th><th>扣费</th><th>状态</th><th>证据轮次</th><th>AI</th><th>创建</th><th>更新</th></tr></thead>
        <tbody><tr v-for="j in data.items" :key="j.id">
          <td class="mono">{{ j.id }}</td><td class="mono">{{ j.device_id.slice(0, 8) }}</td><td>{{ j.items }}</td><td>{{ j.charged }}</td>
          <td><span class="badge" :class="`b-${j.status}`">{{ JOB[j.status] ?? j.status }}</span><div v-if="j.error" class="muted">{{ j.error }}</div></td>
          <td>{{ j.round }}</td><td class="mono">{{ j.provider }}</td><td>{{ time(j.created_at) }}</td><td>{{ time(j.updated_at) }}</td>
        </tr></tbody>
      </table>
      <div v-if="!data.items.length" class="empty">没有任务</div>
    </div>
    <Pager v-model="q.page" :total="data.total" />
  </div>
</template>
