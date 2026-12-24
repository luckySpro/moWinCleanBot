<script setup lang="ts">
import { onMounted, reactive, ref, watch } from 'vue'
import { api, qs } from '../api'
import { CHANNEL, ORDER, money, run, time } from '../util'
import Pager from './Pager.vue'

const props = defineProps<{ me: any }>()
const tab = ref<'orders' | 'codes' | 'plans'>('orders')
const oq = reactive({ q: '', status: '', page: 0 })
const orders = ref<any>({ items: [], total: 0 })
const cq = reactive({ q: '', status: '', page: 0 })
const codes = ref<any>({ items: [], total: 0 })
const plans = ref<any>({ items: [], channels: [] })
const gen = reactive({ kind: 'credits', amount: 10, count: 10, batch: '', expires_days: 90 })
const fresh = ref<string[]>([])

const loadOrders = async () => { orders.value = await api.get(`/orders${qs(oq)}`) }
const loadCodes = async () => { codes.value = await api.get(`/codes${qs(cq)}`) }
const loadPlans = async () => { plans.value = await api.get('/plans') }
onMounted(() => { loadOrders(); loadCodes(); loadPlans() })
// 换筛选条件时回到第一页
watch(() => oq.status, () => { if (oq.page) oq.page = 0; else loadOrders() })
watch(() => cq.status, () => { if (cq.page) cq.page = 0; else loadCodes() })
watch(() => oq.page, loadOrders)
watch(() => cq.page, loadCodes)

async function markPaid(o: any) {
  const note = prompt(`确认订单 ${o.id} 已到账？请填写核对依据（如渠道流水号）`)
  if (note && (await run(api.post(`/orders/${o.id}/mark-paid`, { note }), '已入账'))) loadOrders()
}
async function generate() {
  const r = await run(api.post('/codes', { ...gen, amount: Number(gen.amount), count: Number(gen.count), expires_days: Number(gen.expires_days) || null }))
  if (r) { fresh.value = r.codes; loadCodes() }
}
function copy() { navigator.clipboard.writeText(fresh.value.join('\n')).then(() => run(Promise.resolve(), '已复制')) }
async function savePlan(p: any) {
  if (await run(api.put(`/plans/${p.id}`, { ...p, amount: Number(p.amount), price_cny_fen: Math.round(Number(p.yuan) * 100), price_usd_cents: Math.round(Number(p.usd) * 100) }), '已保存')) loadPlans()
}
function addPlan() { plans.value.items.push({ id: '', name_zh: '', kind: 'credits', amount: 10, yuan: 9.9, usd: 1.99, enabled: true, sort: plans.value.items.length, isNew: true }) }
watch(plans, (p) => { for (const x of p.items) { x.yuan ??= x.price_cny_fen / 100; x.usd ??= x.price_usd_cents / 100 } }, { immediate: true })
</script>

<template>
  <div class="stack">
    <div class="tabs">
      <button :aria-pressed="tab === 'orders'" @click="tab = 'orders'">订单</button>
      <button :aria-pressed="tab === 'codes'" @click="tab = 'codes'">兑换码</button>
      <button :aria-pressed="tab === 'plans'" @click="tab = 'plans'">价格方案</button>
    </div>

    <template v-if="tab === 'orders'">
      <div class="row">
        <input v-model="oq.q" placeholder="订单号、设备、渠道流水号" style="width:260px" @keyup.enter="oq.page = 0; loadOrders()" />
        <select v-model="oq.status"><option value="">全部</option><option v-for="(v, k) in ORDER" :key="k" :value="k">{{ v }}</option></select>
        <span class="spacer" /><span class="muted">已开通渠道：{{ plans.channels.map((c: string) => CHANNEL[c]).join('、') || '无（在部署配置里填写商户资料）' }}</span>
      </div>
      <div class="card table-wrap">
        <table>
          <thead><tr><th>订单号</th><th>设备</th><th>方案</th><th>渠道</th><th>金额</th><th>状态</th><th>渠道流水</th><th>创建</th><th>支付</th><th /></tr></thead>
          <tbody><tr v-for="o in orders.items" :key="o.id">
            <td class="mono">{{ o.id }}</td><td class="mono">{{ o.device_id.slice(0, 8) }}</td><td>{{ o.plan_id }}</td><td>{{ CHANNEL[o.channel] ?? o.channel }}</td>
            <td>{{ money(o.amount, o.currency) }}</td><td><span class="badge" :class="`b-${o.status}`">{{ ORDER[o.status] }}</span></td>
            <td class="mono">{{ o.channel_trade_no ?? '—' }}</td><td>{{ time(o.created_at) }}</td><td>{{ time(o.paid_at) }}</td>
            <td><button v-if="o.status !== 'paid' && props.me.role === 'admin'" class="small" @click="markPaid(o)">手动入账</button></td>
          </tr></tbody>
        </table>
        <div v-if="!orders.items.length" class="empty">没有订单</div>
      </div>
      <Pager v-model="oq.page" :total="orders.total" />
    </template>

    <template v-if="tab === 'codes'">
      <form v-if="props.me.role === 'admin'" class="card row" @submit.prevent="generate">
        <select v-model="gen.kind"><option value="credits">点数</option><option value="subscription">订阅天数</option></select>
        <label class="row">面额<input v-model.number="gen.amount" type="number" min="1" style="width:80px" /></label>
        <label class="row">数量<input v-model.number="gen.count" type="number" min="1" max="1000" style="width:80px" /></label>
        <label class="row">有效期（天）<input v-model.number="gen.expires_days" type="number" min="0" style="width:80px" /></label>
        <input v-model="gen.batch" placeholder="批次名，如 双十二活动" />
        <button class="primary">生成</button>
      </form>
      <div v-if="fresh.length" class="card">
        <div class="row"><h3 style="margin:0">本次生成 {{ fresh.length }} 个</h3><button class="small" @click="copy">复制全部</button><button class="small ghost" @click="fresh = []">收起</button></div>
        <pre class="mono">{{ fresh.join('\n') }}</pre>
      </div>
      <div class="row">
        <input v-model="cq.q" placeholder="兑换码或批次" @keyup.enter="cq.page = 0; loadCodes()" />
        <select v-model="cq.status"><option value="">全部</option><option value="unused">未使用</option><option value="used">已使用</option></select>
        <span class="spacer" /><span class="muted">共 {{ codes.total }} 个</span>
      </div>
      <div class="card table-wrap">
        <table>
          <thead><tr><th>兑换码</th><th>内容</th><th>批次</th><th>使用者</th><th>使用时间</th><th>过期</th><th>生成</th></tr></thead>
          <tbody><tr v-for="c in codes.items" :key="c.code">
            <td class="mono">{{ c.code }}</td><td>{{ c.kind === 'credits' ? `${c.amount} 点` : `${c.amount} 天订阅` }}</td><td>{{ c.batch }}</td>
            <td class="mono">{{ c.used_by ?? '—' }}</td><td>{{ time(c.used_at) }}</td><td>{{ time(c.expires_at) }}</td><td>{{ time(c.created_at) }}</td>
          </tr></tbody>
        </table>
      </div>
      <Pager v-model="cq.page" :total="codes.total" />
    </template>

    <template v-if="tab === 'plans'">
      <p class="muted" style="margin:0">本地规则修复永久免费，只对 AI 分析收费；同一指纹 30 天内复查免费，知识库命中免费。</p>
      <div class="card table-wrap">
        <table>
          <thead><tr><th>ID</th><th>名称</th><th>类型</th><th>数量</th><th>人民币</th><th>美元</th><th>排序</th><th>启用</th><th /></tr></thead>
          <tbody><tr v-for="p in plans.items" :key="p.id + (p.isNew ? '-new' : '')">
            <td><input v-model="p.id" :disabled="!p.isNew" style="width:110px" /></td>
            <td><input v-model="p.name_zh" /></td>
            <td><select v-model="p.kind"><option value="credits">点数</option><option value="subscription">订阅天数</option></select></td>
            <td><input v-model.number="p.amount" type="number" style="width:70px" /></td>
            <td><input v-model.number="p.yuan" type="number" step="0.01" style="width:80px" /></td>
            <td><input v-model.number="p.usd" type="number" step="0.01" style="width:80px" /></td>
            <td><input v-model.number="p.sort" type="number" style="width:60px" /></td>
            <td><input v-model="p.enabled" type="checkbox" /></td>
            <td><button v-if="props.me.role === 'admin'" class="small primary" @click="savePlan(p)">保存</button></td>
          </tr></tbody>
        </table>
      </div>
      <div v-if="props.me.role === 'admin'"><button @click="addPlan">新增方案</button></div>
    </template>
  </div>
</template>

<style scoped>
pre { white-space: pre-wrap; max-height: 240px; overflow: auto; }
</style>
