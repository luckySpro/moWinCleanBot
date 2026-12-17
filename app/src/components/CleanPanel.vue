<script setup lang="ts">
import { computed } from 'vue'
import { t } from '../i18n'
import { settings } from '../settings'
import { doFix, doSuspend, issues, restart, resumeAll, startBoost, startScan, state } from '../store'
import type { PlanItem } from '../types'

const steps = ['boost', 'scan', 'plan', 'fix', 'done'] as const
const order = { welcome: -1, boost: 0, scan: 1, plan: 2, fix: 3, done: 4 }
const stepClass = (s: (typeof steps)[number]) => {
  const cur = order[state.phase], me = order[s]
  return me < cur ? 'done' : me === cur ? 'now' : ''
}
const boostChecked = computed(() => state.boost.filter((b) => b.checked).length)
const fixCount = computed(() => state.plan.filter((p) => p.checked).length)
const count = (c: PlanItem['category']) => issues.value.filter((p) => p.category === c).length
const unknown = computed(() => issues.value.filter((p) => p.verdict === 'unknown').length)

function badge(p: PlanItem & { trusted: boolean }) {
  if (p.trusted) return ['b-trusted', t('trusted')]
  if (p.protected) return ['b-protected', t('v.protected')]
  return [`b-${p.verdict}`, t(`v.${p.verdict}` as 'v.malicious')]
}

function exportReport() {
  const lines = [`# ${t('app')} report · ${new Date().toLocaleString()}`, '']
  for (const p of issues.value) {
    lines.push(`- [${p.checked ? 'x' : ' '}] ${t(`v.${p.verdict}` as 'v.malicious')} · ${p.name}`, `  ${p.location}${p.target ? ' → ' + p.target : ''}`, `  ${p.reason} (${p.source})`)
    for (const a of p.actions) lines.push(`  * ${a.text}`)
  }
  const blob = new Blob([lines.join('\n')], { type: 'text/markdown' })
  const a = document.createElement('a')
  a.href = URL.createObjectURL(blob)
  a.download = `mocleanbot-report-${Date.now()}.md`
  a.click()
  URL.revokeObjectURL(a.href)
}
</script>

<template>
  <div class="clean">
    <div class="steps" role="list">
      <span v-for="s in steps" :key="s" role="listitem" class="step" :class="stepClass(s)">
        {{ stepClass(s) === 'done' ? '✓' : stepClass(s) === 'now' ? '●' : '○' }} {{ t(`step.${s}`) }}
      </span>
    </div>

    <!-- 欢迎 -->
    <div v-if="state.phase === 'welcome'" class="hero-cta">
      <h2>{{ t('app') }}</h2>
      <p class="muted">{{ t('tagline') }}</p>
      <div class="actions start">
        <button class="primary big" :disabled="state.busy" @click="startBoost">{{ t('btn.start') }}</button>
        <button :disabled="state.busy" @click="startScan">{{ t('btn.skipBoost') }}</button>
      </div>
    </div>

    <!-- 急救提速 -->
    <template v-else-if="state.phase === 'boost'">
      <div class="list">
        <label v-for="b in state.boost" :key="b.pid" class="row" :class="{ off: b.decision === 'keep' }">
          <input v-model="b.checked" type="checkbox" :disabled="b.decision === 'keep'" :aria-label="b.name">
          <span class="what"><b>{{ b.name }}</b> <span class="muted">PID {{ b.pid }}<template v-if="b.cpu != null"> · CPU {{ b.cpu.toFixed(1) }}%</template></span>
            <small>{{ b.reason }}</small><small v-if="b.path" class="path">{{ b.path }}</small></span>
          <span class="badge" :class="`b-${b.decision}`">{{ t(`d.${b.decision}`) }}</span>
        </label>
      </div>
      <div class="actions">
        <button :disabled="state.busy" @click="startScan">{{ t('btn.skipBoost') }}</button>
        <button class="primary" :disabled="state.busy || !boostChecked" @click="doSuspend">{{ t('btn.boost', { n: boostChecked }) }}</button>
      </div>
    </template>

    <!-- 深度分析 -->
    <div v-else-if="state.phase === 'scan'" class="scanning">
      <div class="bar big" role="progressbar" :aria-valuenow="state.scanPercent" aria-valuemin="0" aria-valuemax="100"><b :style="{ width: state.scanPercent + '%' }" /></div>
      <p class="muted">{{ state.scanStage || '…' }} · {{ state.scanPercent }}%</p>
    </div>

    <!-- 修复方案 / 执行中 -->
    <template v-else-if="state.phase === 'plan' || state.phase === 'fix'">
      <div class="tiles">
        <div class="tile"><b>{{ state.suspended.length }}</b><span>{{ t('tile.suspended') }}</span></div>
        <div class="tile"><b>{{ count('startup') }}</b><span>{{ t('tile.startup') }}</span></div>
        <div class="tile"><b>{{ count('task') }}</b><span>{{ t('tile.task') }}</span></div>
        <div class="tile"><b>{{ count('browser') }}</b><span>{{ t('tile.browser') }}</span></div>
        <div class="tile"><b>{{ count('service') }}</b><span>{{ t('tile.service') }}</span></div>
        <div class="tile"><b>{{ unknown }}</b><span>{{ t('tile.unknown') }}</span></div>
      </div>
      <div class="list">
        <label v-for="p in issues" :key="p.id" class="row plan">
          <input v-model="p.checked" type="checkbox" :disabled="!p.actions.length || state.phase === 'fix'" :aria-label="p.name">
          <span class="cat">{{ t(`cat.${p.category}`) }}</span>
          <span class="what"><b>{{ p.name }}</b>
            <small>{{ p.reason }} · {{ p.source }}<template v-if="p.confidence"> · {{ Math.round(p.confidence * 100) }}%</template></small>
            <small class="path">{{ p.location }}<template v-if="p.target"> → {{ p.target }}</template><template v-if="p.signer"> · {{ p.signer }}</template></small>
            <small v-for="a in p.actions" :key="a.kind" class="act">↳ {{ a.text }}</small>
            <small v-for="b in p.blocked" :key="b" class="blocked">⛔ {{ t('note.blocked') }}{{ b }}</small>
          </span>
          <span class="badge" :class="badge(p)[0]">{{ badge(p)[1] }}</span>
        </label>
      </div>
      <p v-if="unknown" class="note">☁ {{ t('note.unknown') }}</p>
      <div v-if="state.phase === 'fix'" class="bar" role="progressbar" :aria-valuenow="state.fixPercent"><b :style="{ width: state.fixPercent + '%' }" /></div>
      <div class="actions">
        <button :disabled="state.busy" @click="exportReport">{{ t('btn.export') }}</button>
        <button v-if="state.suspended.length" :disabled="state.busy" @click="resumeAll">{{ t('btn.resumeAll') }}</button>
        <button class="primary" :disabled="state.busy || !fixCount" @click="doFix">
          {{ settings.restorePoint ? t('btn.fix', { n: fixCount }) : t('btn.fixNoRp', { n: fixCount }) }}
        </button>
      </div>
      <p class="note">{{ t('note.fix') }}</p>
    </template>

    <!-- 完成 -->
    <div v-else-if="state.phase === 'done'" class="hero-cta">
      <h2>{{ t('say.done') }}</h2>
      <ul v-if="state.lastSession" class="done-list">
        <li v-for="(e, i) in state.lastSession.entries" :key="i"><span class="badge" :class="e.status === 'done' ? 'b-benign' : 'b-suspicious'">{{ t(`st.${e.status}`) }}</span> {{ e.text }}</li>
      </ul>
      <div class="actions start">
        <button v-if="state.suspended.length" @click="resumeAll">{{ t('btn.resumeAll') }}</button>
        <button class="primary" @click="restart">{{ t('btn.again') }}</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.steps { display: flex; gap: 8px; flex-wrap: wrap; margin-bottom: 16px; }
.step { padding: 4px 12px; border-radius: 999px; border: 1px solid var(--line); font-size: 13px; color: var(--text-3); }
.step.done { background: var(--ok-bg); color: var(--ok); border-color: transparent; }
.step.now { background: var(--accent); color: var(--on-accent); border-color: transparent; font-weight: 600; }
.hero-cta { padding: 40px 8px; }
.hero-cta h2 { font-size: 26px; }
.big { font-size: 16px; padding: 10px 22px; }
.tiles { display: grid; grid-template-columns: repeat(auto-fit, minmax(110px, 1fr)); gap: 10px; margin-bottom: 14px; }
.tile { background: var(--inset); border-radius: 12px; padding: 10px 12px; min-width: 0; }
.tile b { font-size: 24px; display: block; font-variant-numeric: tabular-nums; }
.tile span { font-size: 12px; color: var(--text-3); }
.list { border: 1px solid var(--line); border-radius: 12px; overflow: hidden; background: var(--surface); }
.row { display: grid; grid-template-columns: 22px minmax(0, 1fr) auto; gap: 10px; align-items: start; padding: 10px 12px; border-top: 1px solid var(--line); cursor: pointer; }
.row.plan { grid-template-columns: 22px 72px minmax(0, 1fr) auto; }
.row:first-child { border-top: 0; }
.row.off { opacity: .7; cursor: default; }
.row input { margin-top: 3px; }
.what { min-width: 0; overflow-wrap: anywhere; }
.what small { display: block; color: var(--text-3); }
.what .path { font-family: ui-monospace, Consolas, monospace; font-size: 12px; }
.what .act { color: var(--text-2); }
.what .blocked { color: var(--danger); }
.cat { font-size: 12px; color: var(--text-2); padding-top: 2px; }
.actions { display: flex; gap: 10px; justify-content: flex-end; margin-top: 14px; flex-wrap: wrap; }
.actions.start { justify-content: flex-start; }
.note { font-size: 13px; color: var(--text-3); margin: 8px 0 0; }
.bar { height: 4px; border-radius: 2px; background: var(--line); margin-top: 12px; overflow: hidden; }
.bar.big { height: 8px; border-radius: 4px; margin-top: 40px; }
.bar b { display: block; height: 100%; background: var(--accent); border-radius: inherit; transition: width .3s; }
.done-list { list-style: none; padding: 0; display: grid; gap: 6px; }
@media (max-width: 720px) { .row.plan { grid-template-columns: 22px minmax(0, 1fr) auto; } .row.plan .cat { display: none; } }
</style>
