<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api } from './api'
import { t } from './i18n'
import { settings } from './settings'
import { ensureHelper, mascot, speech, state } from './store'
import type { UpdateStatus } from './types'
import Mascot from './components/Mascot.vue'
import CleanPanel from './components/CleanPanel.vue'
import HistoryPanel from './components/HistoryPanel.vue'
import SettingsPanel from './components/SettingsPanel.vue'
import UpdateDialog from './components/UpdateDialog.vue'

type Tab = 'clean' | 'history' | 'settings'
const q = new URLSearchParams(location.search)
const tab = ref<Tab>((q.get('tab') as Tab) ?? 'clean')
const update = ref<UpdateStatus | null>(null)
const isDemo = ref(true)

onMounted(async () => {
  const a = await api()
  isDemo.value = a.isDemo
  if (a.isDemo) void ensureHelper()
  // 启动 3 秒后检查升级；失败不强制
  setTimeout(async () => {
    try {
      const s = await a.checkUpdate()
      if (s.kind === 'required') update.value = s
      else if (s.kind === 'optional' && localStorage.getItem('mo.update.skip') !== s.latest) update.value = s
    } catch { /* 网络失败本身绝不触发强制 */ }
  }, q.has('fast') ? 0 : 3000)
})
async function toFloat() { await (await api()).showFloat() }
</script>

<template>
  <div class="shell">
    <aside class="side">
      <div class="brand"><h1>{{ t('app') }}</h1><span class="muted">moCleanBot</span></div>
      <Mascot :state="mascot" class="hero-bot" />
      <div class="say" aria-live="polite">{{ speech }}</div>
      <div class="quota muted">
        <div v-if="state.suspended.length">⏸ {{ t('tile.suspended') }}：{{ state.suspended.length }}</div>
        <div v-if="state.helper">⚙ {{ t('set.version', { v: '0.1.0', r: state.helper.rulepack }) }}</div>
        <div v-if="isDemo" class="demo-tag">DEMO</div>
      </div>
    </aside>
    <main class="main">
      <nav class="top">
        <div class="tabs" role="tablist">
          <button v-for="k in (['clean', 'history', 'settings'] as const)" :key="k" role="tab" :aria-selected="tab === k" :class="{ on: tab === k }" @click="tab = k">{{ t(`tab.${k}`) }}</button>
        </div>
        <div class="tools">
          <button class="ghost" :aria-label="settings.theme === 'dark' ? t('btn.theme.light') : t('btn.theme.dark')" @click="settings.theme = settings.theme === 'dark' ? 'light' : 'dark'">{{ settings.theme === 'dark' ? '☾' : '☀' }}</button>
          <button class="ghost" :title="t('btn.float')" @click="toFloat">⤓ {{ t('btn.float') }}</button>
        </div>
      </nav>
      <CleanPanel v-if="tab === 'clean'" />
      <HistoryPanel v-else-if="tab === 'history'" />
      <SettingsPanel v-else />
    </main>
    <UpdateDialog v-if="update" :status="update" @close="update = null" />
  </div>
</template>

<style scoped>
.shell { display: grid; grid-template-columns: 280px minmax(0, 1fr); min-height: 100%; }
.side { background: var(--inset); padding: 20px 18px; border-right: 1px solid var(--line); display: flex; flex-direction: column; gap: 14px; }
.brand { display: flex; align-items: baseline; gap: 8px; }
.brand h1 { font-size: 22px; margin: 0; }
.hero-bot :deep(.bot) { max-width: 210px; }
.say { background: var(--surface); border: 1px solid var(--line); border-radius: 14px; padding: 10px 12px; position: relative; }
.say::before { content: ""; position: absolute; top: -8px; left: 50%; border: 8px solid transparent; border-top: 0; border-bottom-color: var(--line); transform: translateX(-50%); }
.quota { margin-top: auto; font-size: 12px; border-top: 1px dashed var(--line); padding-top: 10px; display: grid; gap: 2px; }
.demo-tag { justify-self: start; background: var(--info-bg); color: var(--info); border-radius: 6px; padding: 0 6px; font-weight: 600; }
.main { padding: 16px 22px 28px; min-width: 0; }
.top { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 16px; flex-wrap: wrap; }
.tabs { display: flex; gap: 4px; background: var(--inset); padding: 4px; border-radius: 12px; }
.tabs button { border: 0; background: transparent; color: var(--text-2); padding: 5px 14px; }
.tabs button.on { background: var(--surface); color: var(--text); font-weight: 600; box-shadow: 0 1px 0 var(--line); }
.tools { display: flex; gap: 4px; }
@media (max-width: 720px) {
  .shell { grid-template-columns: 1fr; }
  .side { border-right: 0; border-bottom: 1px solid var(--line); display: grid; grid-template-columns: 110px minmax(0, 1fr); align-items: center; }
  .brand, .quota { grid-column: 1 / -1; }
  .quota { margin-top: 0; }
  .main { padding: 14px; }
}
</style>
