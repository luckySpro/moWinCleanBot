<script setup lang="ts">
import { time } from '../util'
defineProps<{ rows: any[] }>()
const KIND: Record<string, string> = { trial: '免费体验', credits: '点数', subscription: '订阅' }
const REASON: Record<string, string> = { analyze: 'AI 分析', refund: '失败退回', redeem: '兑换码', order: '订单', admin: '后台发放', bind: '绑定合并' }
</script>

<template>
  <table v-if="rows.length"><thead><tr><th>时间</th><th>类型</th><th>变化</th><th>原因</th><th>关联</th></tr></thead>
    <tbody><tr v-for="l in rows" :key="l.id"><td>{{ time(l.created_at) }}</td><td>{{ KIND[l.kind] ?? l.kind }}</td>
      <td>{{ l.kind === 'subscription' && l.reason === 'analyze' ? '计入公平使用' : (l.delta > 0 ? '+' : '') + l.delta + (l.kind === 'subscription' ? ' 天' : '') }}</td>
      <td>{{ REASON[l.reason] ?? l.reason }}</td><td class="mono">{{ l.ref }}</td></tr></tbody></table>
  <p v-else class="muted">没有流水</p>
</template>
