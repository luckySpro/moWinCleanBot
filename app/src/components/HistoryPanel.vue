<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api } from '../api'
import { t } from '../i18n'
import { ensureHelper, errText } from '../store'
import type { Session } from '../types'

const list = ref<Session[]>([])
const err = ref('')
const busy = ref(false)
async function load() {
  try { list.value = await (await api()).sessions() } catch (e) { err.value = errText(e) }
}
async function undo(s: Session, i?: number) {
  if (busy.value) return
  busy.value = true
  err.value = ''
  try {
    await ensureHelper() // 没开自动提速时助手还没启动
    const n = await (await api()).undo(s.id, i)
    list.value = list.value.map((x) => (x.id === n.id ? n : x))
    if (n.errors?.length) err.value = n.errors.join('；')
  } catch (e) { err.value = errText(e) } finally { busy.value = false }
}
onMounted(load)
</script>

<template>
  <div>
    <p v-if="err" class="err">{{ err }}</p>
    <p v-if="!list.length" class="muted">{{ t('hist.empty') }}</p>
    <article v-for="s in list" :key="s.id" class="sess">
      <header>
        <div><b>{{ s.label }}</b><div class="muted small">{{ new Date(s.createdAt).toLocaleString() }} · {{ s.restorePoint ? t('hist.rp') : t('hist.norp') }}</div></div>
        <button :disabled="busy || !s.entries.some((e) => e.undoable)" @click="undo(s)">{{ t('btn.undoAll') }}</button>
      </header>
      <ul>
        <li v-for="(e, i) in s.entries" :key="i">
          <span class="badge" :class="e.status === 'done' ? 'b-benign' : e.status === 'undone' ? 'b-unknown' : 'b-suspicious'">{{ t(`st.${e.status}`) }}</span>
          <span class="txt">{{ e.text }}<small v-if="e.reason" class="muted"> · {{ e.reason }}</small></span>
          <button v-if="e.undoable" class="ghost" :disabled="busy" @click="undo(s, i)">{{ t('btn.undo') }}</button>
        </li>
      </ul>
    </article>
  </div>
</template>

<style scoped>
.sess { background: var(--surface); border: 1px solid var(--line); border-radius: 12px; padding: 12px 14px; margin-bottom: 12px; }
header { display: flex; justify-content: space-between; gap: 12px; align-items: center; flex-wrap: wrap; }
.small { font-size: 12px; }
ul { list-style: none; padding: 0; margin: 10px 0 0; display: grid; gap: 6px; }
li { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; gap: 8px; align-items: center; }
.txt { overflow-wrap: anywhere; min-width: 0; }
.err { color: var(--danger); }
</style>
