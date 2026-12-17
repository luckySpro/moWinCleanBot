<script setup lang="ts">
import { onMounted, reactive, ref, watch } from 'vue'
import { api, qs } from '../api'
import { ORDER, ago, money, run, time } from '../util'
import Pager from './Pager.vue'
import GrantForm from './GrantForm.vue'
import Ledger from './Ledger.vue'

const props = defineProps<{ me: any }>()
const q = reactive({ q: '', page: 0 })
const data = ref<any>({ items: [], total: 0 })
const u = ref<any>(null)
async function load() { data.value = await api.get(`/users${qs(q)}`) }
async function open(id: number) { u.value = await api.get(`/users/${id}`) }
onMounted(load)
watch(() => q.page, load)
const now = () => Date.now() / 1000
async function disable(b: boolean) {
  const note = b ? prompt('停用原因（内部备注）') : null
  if (b && !note) return
  if (await run(api.post(`/users/${u.value.user.id}/disable`, { disabled: b, note }), b ? '已停用' : '已启用')) { open(u.value.user.id); load() }
}
</script>

<template>
  <div class="stack">
    <div class="row">
      <input v-model="q.q" placeholder="邮箱或备注" style="width:260px" @keyup.enter="q.page = 0; load()" />
      <button @click="q.page = 0; load()">搜索</button>
      <span class="spacer" /><span class="muted">共 {{ data.total }} 个账号 · 账号由客户端「绑定账号」创建，点数与订阅在多台设备间共享</span>
    </div>
    <div class="card table-wrap">
      <table>
        <thead><tr><th>邮箱</th><th>设备数</th><th>点数</th><th>订阅至</th><th>状态</th><th>注册</th></tr></thead>
        <tbody><tr v-for="x in data.items" :key="x.id" class="click" @click="open(x.id)">
          <td><b>{{ x.email }}</b><div class="muted">{{ x.note }}</div></td><td>{{ x.devices }}</td><td>{{ x.credits }}</td>
          <td>{{ x.sub_until && x.sub_until > now() ? time(x.sub_until) : '—' }}</td>
          <td><span class="badge" :class="x.disabled ? 'b-banned' : 'b-ok'">{{ x.disabled ? '停用' : '正常' }}</span></td><td>{{ time(x.created_at) }}</td>
        </tr></tbody>
      </table>
      <div v-if="!data.items.length" class="empty">还没有账号</div>
    </div>
    <Pager v-model="q.page" :total="data.total" />
    <template v-if="u">
      <div class="drawer-mask" @click="u = null" />
      <aside class="drawer" role="dialog" aria-label="账号详情">
        <div class="row"><h2 style="margin:0">{{ u.user.email }}</h2><span class="spacer" /><button class="ghost" @click="u = null">关闭</button></div>
        <div class="card grid3">
          <div><span class="muted">点数</span><br />{{ u.user.credits }}</div>
          <div><span class="muted">订阅至</span><br />{{ time(u.user.sub_until) }}</div>
          <div><span class="muted">注册</span><br />{{ time(u.user.created_at) }}</div>
          <div><button v-if="!u.user.disabled" class="danger" @click="disable(true)">停用账号</button><button v-else @click="disable(false)">启用账号</button></div>
        </div>
        <div v-if="props.me.role === 'admin'" class="card"><h3>调整额度</h3><GrantForm :path="`/users/${u.user.id}/grant`" @done="open(u.user.id)" /></div>
        <div class="card"><h3>设备</h3>
          <table><tbody><tr v-for="x in u.devices" :key="x.id"><td class="mono">{{ x.id }}</td><td>{{ x.version }}</td><td>{{ x.os }}</td><td>{{ ago(x.last_seen) }}</td></tr></tbody></table></div>
        <div class="card"><h3>额度流水</h3><Ledger :rows="u.ledger" /></div>
        <div class="card"><h3>订单</h3>
          <table v-if="u.orders.length"><tbody><tr v-for="o in u.orders" :key="o.id"><td class="mono">{{ o.id }}</td><td>{{ o.plan_id }}</td><td>{{ money(o.amount, o.currency) }}</td><td><span class="badge" :class="`b-${o.status}`">{{ ORDER[o.status] }}</span></td><td>{{ time(o.created_at) }}</td></tr></tbody></table>
          <p v-else class="muted">没有订单</p></div>
      </aside>
    </template>
  </div>
</template>
