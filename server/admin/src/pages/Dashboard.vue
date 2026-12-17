<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { api } from '../api'
import { KSTATUS, RSTATUS, VERDICT, money, time } from '../util'

const d = ref<any>(null)
onMounted(async () => { d.value = await api.get('/dashboard') })
const max = (a: any[]) => Math.max(1, ...a.map((x) => x.n))
const kb = computed(() => d.value ? Object.entries(d.value.knowledge as Record<string, number>) : [])
</script>

<template>
  <div v-if="d" class="stack">
    <div v-if="d.dev_key" class="notice warn">当前使用开发签名密钥，只能用于测试。正式部署前运行 <code>mowin-server keygen</code> 并设置 MOWIN_SIGNING_KEY，客户端用对应公钥编译。</div>
    <div v-if="d.ai_provider === 'none'" class="notice warn">没有配置 AI：未知项会全部进入「审核队列」等待人工判定。在部署配置里填 ANTHROPIC_API_KEY 或 MOWIN_OPENAI_KEY 即可启用。</div>
    <div class="kpi">
      <div class="card"><b>{{ d.devices }}</b><span>设备（24 小时活跃 {{ d.devices_active }}）</span></div>
      <div class="card"><b>{{ d.users }}</b><span>账号 · 订阅中 {{ d.subscribers }}</span></div>
      <div class="card"><b>{{ d.fingerprints }}</b><span>应用指纹</span></div>
      <div class="card"><b>{{ d.review }}</b><span><a href="#/review">待审核</a></span></div>
      <div class="card"><b>{{ d.jobs_today }}</b><span>今日 AI 任务<template v-if="d.jobs_failed_today">（失败 {{ d.jobs_failed_today }}）</template></span></div>
      <div class="card"><b>{{ money(d.revenue_30d.CNY ?? 0) }}</b><span>近 30 天收入<template v-if="d.revenue_30d.USD"> + {{ money(d.revenue_30d.USD, 'USD') }}</template></span></div>
    </div>
    <div class="grid2">
      <div class="card">
        <h2>知识库</h2>
        <div class="chips">
          <span v-for="[k, v] in kb" :key="k" class="badge" :class="`b-${k}`">{{ KSTATUS[k] ?? k }} {{ v }}</span>
        </div>
        <h3 style="margin-top:14px">有效判定</h3>
        <div class="chips">
          <span v-for="(v, k) in d.verdicts" :key="k" class="badge" :class="`b-${k}`">{{ VERDICT[k] ?? k }} {{ v }}</span>
          <span v-if="!Object.keys(d.verdicts).length" class="muted">还没有判定</span>
        </div>
      </div>
      <div class="card">
        <h2>规则</h2>
        <div class="chips">
          <span v-for="(v, k) in d.rules" :key="k" class="badge" :class="`b-${k}`">{{ RSTATUS[k] ?? k }} {{ v }}</span>
        </div>
        <p class="muted" style="margin:14px 0 0">最新规则包 <b class="mono">{{ d.rulepack }}</b> · <a href="#/packs">发布管理</a></p>
        <p class="muted" style="margin:4px 0 0">AI：{{ d.ai_provider }} · 支付渠道：{{ d.channels.length ? d.channels.join('、') : '未配置' }}</p>
      </div>
      <div class="card">
        <h2>近 14 天新设备</h2>
        <div class="bars" role="img" :aria-label="`近 14 天新设备 ${d.new_devices_by_day.map((x: any) => x.n).join('、')}`">
          <div v-for="x in d.new_devices_by_day" :key="x.day" :style="{ height: (x.n / max(d.new_devices_by_day)) * 100 + '%' }" :title="`${time(x.day).slice(5, 10)}：${x.n}`" />
        </div>
        <p v-if="!d.new_devices_by_day.length" class="muted">暂无数据</p>
      </div>
      <div class="card">
        <h2>近 14 天 AI 任务</h2>
        <div class="bars" role="img" :aria-label="`近 14 天 AI 任务 ${d.jobs_by_day.map((x: any) => x.n).join('、')}`">
          <div v-for="x in d.jobs_by_day" :key="x.day" :style="{ height: (x.n / max(d.jobs_by_day)) * 100 + '%' }" :title="`${time(x.day).slice(5, 10)}：${x.n}`" />
        </div>
        <p v-if="!d.jobs_by_day.length" class="muted">暂无数据</p>
      </div>
    </div>
    <div class="card">
      <h2>上次每日流水线</h2>
      <p v-if="!d.last_daily" class="muted">还没有运行过（每天定时运行，也可在「设置」里手动运行）。</p>
      <p v-else>{{ time(d.last_daily.at) }}：新增临时规则 {{ d.last_daily.report.provisional }}，候选正式规则 {{ d.last_daily.report.candidates.length }}，
        灰度转全量 {{ d.last_daily.report.promoted.length }}，自动下线规则 {{ d.last_daily.report.retired_rules.length }}、判定 {{ d.last_daily.report.retired_fingerprints }}</p>
    </div>
  </div>
  <div v-else class="empty">加载中…</div>
</template>
