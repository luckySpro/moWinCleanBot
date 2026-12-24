<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { api } from './api'
import { t } from './i18n'
import { settings } from './settings'
import { doFix, groups, quickBoost, rescan, resumeAll, startScan, state, toFix } from './store'
import type { UpdateStatus } from './types'
import Mascot from './components/Mascot.vue'
import Icon from './components/Icon.vue'
import BoostView from './components/BoostView.vue'
import ResultsView from './components/ResultsView.vue'
import CategoryDrawer from './components/CategoryDrawer.vue'
import HistoryPanel from './components/HistoryPanel.vue'
import SettingsPanel from './components/SettingsPanel.vue'
import UpdateDialog from './components/UpdateDialog.vue'

type Tab = 'home' | 'history' | 'settings'
const q = new URLSearchParams(location.search)
const tab = ref<Tab>((q.get('tab') as Tab) ?? 'home')
const update = ref<UpdateStatus | null>(null)
const isDemo = ref(true)

onMounted(async () => {
  const a = await api()
  isDemo.value = a.isDemo
  // 打开即提速：核心亮点，默认开启
  if (settings.autoBoost && !q.has('noboost')) void quickBoost()
  setTimeout(async () => {
    try {
      const s = await a.checkUpdate()
      if (s.kind === 'required') update.value = s
      else if (s.kind === 'optional' && localStorage.getItem('mo.update.skip') !== s.latest) update.value = s
    } catch { /* 网络失败本身绝不触发强制 */ }
  }, q.has('fast') ? 0 : 3000)
  if (q.get('view') === 'results') {
    const stop = watch(() => state.scannedAt, (v) => { if (v) { state.phase = 'results'; stop() } }, { immediate: true })
  }
  const g = q.get('open')
  if (g) watch(() => state.phase, (p) => { if (p === 'results') state.openGroup = g as typeof state.openGroup }, { immediate: true })
})

const doneCount = computed(() => state.lastSession?.entries.filter((e) => e.status === 'done').length ?? 0)
const failCount = computed(() => state.lastSession?.entries.filter((e) => e.status === 'failed' || e.status === 'skipped').length ?? 0)
const crumb = computed(() => {
  if (tab.value !== 'home') return t(`nav.${tab.value}`)
  switch (state.phase) {
    case 'start': case 'boosting': case 'boosted': return t('boost.title')
    case 'results': return t('res.title')
    case 'fixing': return t('step.fix')
    default: return t('done.title')
  }
})
const crumbMeta = computed(() => {
  if (tab.value !== 'home') return ''
  if (state.phase === 'boosted' && state.boostMs && !state.boostFailed) return t('boost.time', { s: (state.boostMs / 1000).toFixed(1) })
  if (state.phase === 'results') return t('res.meta', { n: groups.value.reduce((a, g) => a + g.items.length, 0) })
  return ''
})
async function toFloat() { await (await api()).showFloat() }
function goResults() { state.phase = 'results' }
</script>

<template>
  <div class="win">
    <nav class="rail" :aria-label="t('app')">
      <div class="logo" :title="t('app')"><Mascot state="idle" mini /></div>
      <button :class="{ on: tab === 'home' }" :aria-label="t('nav.home')" :title="t('nav.home')" @click="tab = 'home'"><Icon name="home" /></button>
      <button :class="{ on: tab === 'history' }" :aria-label="t('nav.history')" :title="t('nav.history')" @click="tab = 'history'"><Icon name="hist" /></button>
      <span class="sp" />
      <button :aria-label="settings.theme === 'dark' ? t('btn.theme.light') : t('btn.theme.dark')" @click="settings.theme = settings.theme === 'dark' ? 'light' : 'dark'">{{ settings.theme === 'dark' ? '☾' : '☀' }}</button>
      <button :class="{ on: tab === 'settings' }" :aria-label="t('nav.settings')" :title="t('nav.settings')" @click="tab = 'settings'"><Icon name="gear" /></button>
    </nav>
    <div class="body">
      <header class="topbar">
        <div class="crumbs"><b>{{ crumb }}</b><span v-if="crumbMeta">· {{ crumbMeta }}</span><span v-if="isDemo" class="chip">DEMO</span></div>
        <div class="tools">
          <span v-if="state.suspended.length && tab === 'home' && state.phase !== 'boosted'" class="chip ok">⏸ {{ t('boost.big', { n: state.suspended.length }) }}</span>
          <button class="ghost" @click="toFloat">⤓ {{ t('btn.float') }}</button>
        </div>
      </header>
      <main class="content">
        <p v-if="state.error && !(state.scanFailed && tab === 'home' && state.phase === 'boosted')" class="err" role="alert">{{ t('say.error', { msg: state.error }) }}</p>
        <template v-if="tab === 'home'">
          <BoostView v-if="['start', 'boosting', 'boosted'].includes(state.phase)" @results="goResults" />
          <ResultsView v-else-if="state.phase === 'results'" />
          <div v-else class="fixing">
            <Mascot :state="state.phase === 'fixing' ? 'fix' : 'done'" class="fb" />
            <div class="fm">
              <h2>{{ state.phase === 'fixing' ? t('say.fix') : t('done.title') }}</h2>
              <div v-if="state.phase === 'fixing'" class="bar big"><b :style="{ width: state.fixPercent + '%' }" /></div>
              <template v-else>
                <p class="muted">{{ t('done.sub', { n: doneCount }) }}</p>
                <p v-if="failCount" class="warn">{{ t('done.failed', { n: failCount }) }}</p>
                <ul class="done-list">
                  <li v-for="(e, i) in state.lastSession?.entries ?? []" :key="i"><span class="tag" :class="e.status === 'done' ? 't-lo' : 't-mid'">{{ t(`st.${e.status}`) }}</span> {{ e.text }}<small v-if="e.reason" class="muted"> · {{ e.reason }}</small></li>
                </ul>
              </template>
            </div>
          </div>
        </template>
        <HistoryPanel v-else-if="tab === 'history'" />
        <SettingsPanel v-else />
      </main>
      <footer v-if="tab === 'home' && state.phase !== 'start' && state.phase !== 'boosting' && !(state.phase === 'boosted' && state.boostFailed)" class="dock">
        <template v-if="state.phase === 'boosted'">
          <div class="sum"><span>{{ state.suspended.length ? t('boost.fast') : t('boost.none') }}</span><span v-if="state.suspended.length" class="muted">{{ t('boost.persist') }}</span></div>
          <div class="btns">
            <button v-if="state.suspended.length" class="ghost" :disabled="state.resuming" @click="resumeAll">{{ t('boost.resumeAll') }}</button>
            <button class="primary" :disabled="!state.scannedAt" @click="goResults">{{ t('btn.results') }}</button>
          </div>
        </template>
        <template v-else-if="state.phase === 'results'">
          <div class="sum"><span>{{ t('res.sel', { n: toFix.length, c: groups.filter((g) => g.on && g.id !== 'unknown' && g.selected.length).length }) }}</span><span class="muted">{{ t('res.safe') }}</span></div>
          <div class="btns">
            <button class="ghost" :disabled="state.scanning" @click="startScan(false)">{{ state.scanning ? `${t('float.scanning')} ${state.scanPercent}%` : t('res.rescan') }}</button>
            <button class="primary" :disabled="state.busy || !toFix.length" @click="doFix">{{ t('res.fix', { n: toFix.length }) }}</button>
          </div>
        </template>
        <template v-else-if="state.phase === 'done'">
          <div class="sum"><span>{{ t('done.sub', { n: doneCount }) }}</span></div>
          <div class="btns">
            <button class="ghost" @click="tab = 'history'">{{ t('nav.history') }}</button>
            <button class="primary" @click="rescan">{{ t('res.rescan') }}</button>
          </div>
        </template>
      </footer>
    </div>
    <CategoryDrawer v-if="state.openGroup && tab === 'home' && state.phase === 'results'" />
    <UpdateDialog v-if="update" :status="update" @close="update = null" />
  </div>
</template>

<style scoped>
.win { height: 100%; display: grid; grid-template-columns: 64px minmax(0, 1fr); grid-template-rows: minmax(0, 1fr);
  background: radial-gradient(900px 500px at 82% -10%, var(--accent-glow), transparent 60%), var(--bg-2); }
.rail { background: var(--bg); border-right: 1px solid var(--line); display: flex; flex-direction: column; align-items: center; padding: 12px 0; gap: 6px; }
.rail .logo { width: 40px; height: 40px; border-radius: 12px; background: var(--inset); display: grid; place-items: center; overflow: hidden; margin-bottom: 10px; }
.rail .logo :deep(.bot) { width: 36px; }
.rail button { width: 46px; height: 46px; border-radius: 12px; display: grid; place-items: center; color: var(--text-3); border: 0; background: transparent; padding: 0; }
.rail button.on { background: var(--accent-soft); color: var(--accent); }
.rail .sp { flex: 1; }
.body { min-width: 0; min-height: 0; display: grid; grid-template-rows: auto minmax(0, 1fr) auto; }
.topbar { display: flex; align-items: center; justify-content: space-between; padding: 10px 20px; gap: 12px; flex-wrap: wrap; }
.crumbs { display: flex; gap: 6px; align-items: center; font-size: 13px; color: var(--text-3); flex-wrap: wrap; }
.crumbs b { color: var(--text); font-size: 14px; }
.tools { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
.content { overflow: auto; padding: 0 20px 16px; min-height: 0; }
.dock { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 12px 20px; border-top: 1px solid var(--line);
  background: var(--glass); backdrop-filter: blur(14px); flex-wrap: wrap; }
.dock .sum { display: flex; gap: 14px; align-items: center; flex-wrap: wrap; font-size: 13px; color: var(--text-2); min-width: 0; }
.dock .btns { display: flex; gap: 8px; }
.err { background: var(--danger-bg); color: var(--danger); border-radius: 10px; padding: 8px 12px; margin: 0 0 12px; }
.fixing { display: grid; grid-template-columns: 260px minmax(0, 1fr); gap: 24px; align-items: center; padding: 20px; background: var(--glass); border: 1px solid var(--line); border-radius: 22px; }
.fb :deep(.bot) { max-width: 230px; }
.fm h2 { font-size: 26px; margin-bottom: 10px; }
.warn { color: var(--warn); }
.bar.big { height: 8px; border-radius: 4px; }
.done-list { list-style: none; padding: 0; margin: 10px 0 0; display: grid; gap: 6px; max-height: 360px; overflow: auto; }
@media (max-width: 760px) { .fixing { grid-template-columns: 1fr; } .fb :deep(.bot) { max-width: 160px; } }
</style>
