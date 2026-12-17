<script setup lang="ts">
import { onMounted, reactive, ref, watch } from 'vue'
import { api, qs } from '../api'
import { ORDER, ago, money, run, time } from '../util'
import Pager from './Pager.vue'
import GrantForm from './GrantForm.vue'
import Ledger from './Ledger.vue'

const props = defineProps<{ me: any }>()
const q = reactive({ q: '', status: '', page: 0 })
const data = ref<any>({ items: [], total: 0 })
const d = ref<any>(null)
async function load() { data.value = await api.get(`/devices${qs(q)}`) }
async function open(id: string) { d.value = await api.get(`/devices/${id}`) }
onMounted(load)
watch(() => [q.status, q.page], load)
const now = () => Date.now() / 1000
async function ban(b: boolean) {
  if (await run(api.post(`/devices/${d.value.device.id}/ban`, { banned: b }), b ? '已停用' : '已启用')) { open(d.value.device.id); load() }
}
</script>

<template>
  <div class="stack">
    <div class="row">
      <input v-model="q.q" placeholder="设备 ID、绑定邮箱、版本" style="width:260px" @keyup.enter="q.page = 0; load()" />
      <div class="tabs">
        <button v-for="[k, v] in [['', '全部'], ['bound', '已绑定账号'], ['subscribed', '设备订阅'], ['banned', '已停用']]" :key="k" :aria-pressed="q.status === k" @click="q.status = k; q.page = 0">{{ v }}</button>
      </div>
      <span class="spacer" /><span class="muted">共 {{ data.total }} 台</span>
    </div>
    <div class="card table-wrap">
      <table>
        <thead><tr><th>设备</th><th>账号</th><th>版本 / 系统</th><th>规则包</th><th>体验 / 点数</th><th>订阅</th><th>注册</th><th>最近活跃</th></tr></thead>
        <tbody><tr v-for="x in data.items" :key="x.id" class="click" @click="open(x.id)">
          <td class="mono">{{ x.id }}<span v-if="x.banned" class="badge b-banned">停用</span><div class="muted">分桶 {{ x.bucket }}</div></td>
          <td>{{ x.email ?? '—' }}</td><td>{{ x.version }}<div class="muted">{{ x.os }}</div></td><td class="mono">{{ x.rulepack || '—' }}</td>
          <td>{{ x.trial_left }} / {{ x.credits }}</td><td>{{ x.sub_until && x.sub_until > now() ? time(x.sub_until) : '—' }}</td>
          <td>{{ time(x.created_at) }}</td><td>{{ ago(x.last_seen) }}</td>
        </tr></tbody>
      </table>
      <div v-if="!data.items.length" class="empty">没有设备</div>
    </div>
    <Pager v-model="q.page" :total="data.total" />
    <template v-if="d">
      <div class="drawer-mask" @click="d = null" />
      <aside class="drawer" role="dialog" aria-label="设备详情">
        <div class="row"><h2 style="margin:0">设备</h2><span class="spacer" /><button class="ghost" @click="d = null">关闭</button></div>
        <div class="card">
          <p class="mono">{{ d.device.id }}</p>
          <div class="grid3">
            <div><span class="muted">账号</span><br />{{ d.device.email ?? '未绑定' }}</div>
            <div><span class="muted">版本</span><br />{{ d.device.version }}</div>
            <div><span class="muted">系统</span><br />{{ d.device.os }}</div>
            <div><span class="muted">免费体验</span><br />{{ d.quota.trial_left }}</div>
            <div><span class="muted">可用点数</span><br />{{ d.quota.credits }}</div>
            <div><span class="muted">订阅至</span><br />{{ time(d.quota.subscription_until) }}</div>
            <div><span class="muted">AI 任务</span><br />{{ d.jobs }}</div>
            <div><span class="muted">反馈</span><br />{{ Object.entries(d.feedback).map(([k, v]) => `${k} ${v}`).join('，') || '—' }}</div>
            <div><span class="muted">最近活跃</span><br />{{ time(d.device.last_seen) }}</div>
          </div>
          <div class="row" style="margin-top:10px">
            <button v-if="!d.device.banned" class="danger" @click="ban(true)">停用设备</button>
            <button v-else @click="ban(false)">启用设备</button>
          </div>
        </div>
        <div v-if="props.me.role === 'admin'" class="card"><h3>调整额度</h3><p class="muted">已绑定账号时，点数与订阅发放到账号上。</p><GrantForm :path="`/devices/${d.device.id}/grant`" allow-trial @done="open(d.device.id)" /></div>
        <div class="card"><h3>额度流水</h3><Ledger :rows="d.ledger" /></div>
        <div class="card"><h3>订单</h3>
          <table v-if="d.orders.length"><tbody><tr v-for="o in d.orders" :key="o.id"><td class="mono">{{ o.id }}</td><td>{{ o.plan_id }}</td><td>{{ money(o.amount, o.currency) }}</td><td><span class="badge" :class="`b-${o.status}`">{{ ORDER[o.status] }}</span></td><td>{{ time(o.created_at) }}</td></tr></tbody></table>
          <p v-else class="muted">没有订单</p></div>
      </aside>
    </template>
  </div>
</template>
