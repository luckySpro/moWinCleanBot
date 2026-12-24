<script setup lang="ts">
import { ref } from 'vue'
import { version } from '../../package.json'
import { api } from '../api'
import { LANGS, lang, setLang, t } from '../i18n'
import { resetSettings, settings, validateTrusted } from '../settings'
import { errText, state } from '../store'
import type { UpdateStatus } from '../types'

const draft = ref('')
const draftErr = ref('')
const upd = ref<UpdateStatus | null>(null)

function add() {
  const e = validateTrusted(draft.value)
  if (e) { draftErr.value = t(`set.err.${e}` as 'set.err.empty'); return }
  settings.trusted.push(draft.value.trim())
  draft.value = ''
  draftErr.value = ''
}
const checking = ref(false)
async function check() {
  checking.value = true
  try { upd.value = await (await api()).checkUpdate() } catch (e) { upd.value = { kind: 'unknown', reason: errText(e) } } finally { checking.value = false }
}
async function page() { await (await api()).openDownloadPage() }
</script>

<template>
  <div class="settings">
    <p v-if="state.helper?.demo" class="demo">{{ t('set.demo') }}</p>
    <section>
      <h3>{{ t('set.appearance') }}</h3>
      <div class="field"><span>{{ t('set.theme') }}</span>
        <span class="seg">
          <button :aria-pressed="settings.theme === 'dark'" @click="settings.theme = 'dark'">{{ t('btn.theme.dark') }}</button>
          <button :aria-pressed="settings.theme === 'light'" @click="settings.theme = 'light'">{{ t('btn.theme.light') }}</button>
        </span></div>
      <div class="field"><label for="lang">{{ t('set.lang') }}</label>
        <select id="lang" :value="lang" @change="setLang(($event.target as HTMLSelectElement).value as typeof lang)">
          <option v-for="l in LANGS" :key="l.id" :value="l.id">{{ l.label }}</option>
        </select></div>
    </section>
    <section>
      <h3>{{ t('set.safety') }}</h3>
      <label class="check"><input v-model="settings.autoBoost" type="checkbox"> {{ t('set.autoBoost') }}</label>
      <label class="check"><input v-model="settings.restorePoint" type="checkbox"> {{ t('set.restorePoint') }}</label>
      <label class="check"><input v-model="settings.protectWindowed" type="checkbox"> {{ t('set.protectWindowed') }}</label>
      <label class="check"><input v-model="settings.autoFloat" type="checkbox"> {{ t('set.autoFloat') }}</label>
    </section>
    <section>
      <h3>{{ t('set.trusted') }}</h3>
      <p class="muted small">{{ t('set.trustedHint') }}</p>
      <ul class="trusted">
        <li v-for="(p, i) in settings.trusted" :key="p"><code>{{ p }}</code><button class="ghost" @click="settings.trusted.splice(i, 1)">{{ t('btn.remove') }}</button></li>
      </ul>
      <form class="add" @submit.prevent="add">
        <input v-model="draft" type="text" :placeholder="t('set.trustedPh')" :aria-invalid="!!draftErr">
        <button type="submit">{{ t('btn.add') }}</button>
        <span v-if="draftErr" class="err">{{ draftErr }}</span>
      </form>
      <button class="reset" @click="resetSettings">{{ t('btn.reset') }}</button>
    </section>
    <section>
      <h3>{{ t('set.about') }}</h3>
      <p class="muted">{{ t('set.version', { v: version, r: state.helper?.rulepack ?? '—' }) }} · M&amp;J Group · 473276@qq.com</p>
      <button :disabled="checking" @click="check">{{ t('set.checkUpdate') }}</button>
      <span v-if="upd" class="muted upd">
        <template v-if="upd.kind === 'up_to_date'">{{ t('up.uptodate') }}</template>
        <template v-else-if="upd.kind === 'unknown'">{{ t('up.unknown', { r: upd.reason }) }}</template>
        <template v-else>{{ t('up.optional.title', { v: upd.latest }) }} <button @click="page">{{ t('up.download') }}</button></template>
      </span>
    </section>
  </div>
</template>

<style scoped>
.settings { display: grid; gap: 14px; max-width: 720px; }
section { background: var(--surface); border: 1px solid var(--line); border-radius: 12px; padding: 14px 16px; }
h3 { font-size: 16px; }
.field { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 6px 0; flex-wrap: wrap; }
.seg { display: inline-flex; gap: 6px; }
.check { display: flex; gap: 8px; align-items: center; padding: 4px 0; }
.small { font-size: 12px; margin-top: 0; }
.trusted { list-style: none; padding: 0; margin: 0 0 8px; display: grid; gap: 4px; }
.trusted li { display: flex; justify-content: space-between; align-items: center; gap: 8px; background: var(--inset); border-radius: 8px; padding: 2px 4px 2px 10px; }
code { overflow-wrap: anywhere; min-width: 0; }
.add { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
.add input { flex: 1 1 220px; }
.err { color: var(--danger); font-size: 13px; }
.reset { margin-top: 10px; }
.upd { margin-left: 10px; }
.demo { background: var(--info-bg); color: var(--info); border-radius: 10px; padding: 8px 12px; margin: 0; }
</style>
