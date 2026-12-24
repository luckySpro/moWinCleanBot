<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api } from '../api'
import { t } from '../i18n'
import type { Session } from '../types'
import FileHistory from '../files/FileHistory.vue'

const list = ref<Session[]>([])
const err = ref('')
const fileCount = ref(0)
async function load() { list.value = await (await api()).sessions() }
async function undo(s: Session, i?: number) {
  err.value = ''
  try {
    const n = await (await api()).undo(s.id, i)
    list.value = list.value.map((x) => (x.id === n.id ? n : x))
  } catch (e) { err.value = String(e) }
}
onMounted(load)
</script>

<template>
  <div>
    <p v-if="err" class="err">{{ err }}</p>
    <p v-if="!list.length && !fileCount" class="muted">{{ t('hist.empty') }}</p>
    <article v-for="s in list" :key="s.id" class="sess">
      <header>
        <div><b>{{ s.label }}</b><div class="muted small">{{ new Date(s.createdAt).toLocaleString() }} · {{ s.restorePoint ? t('hist.rp') : t('hist.norp') }}</div></div>
        <button :disabled="!s.entries.some((e) => e.undoable)" @click="undo(s)">{{ t('btn.undoAll') }}</button>
      </header>
      <ul>
        <li v-for="(e, i) in s.entries" :key="i">
          <span class="badge" :class="e.status === 'done' ? 'b-benign' : e.status === 'undone' ? 'b-unknown' : 'b-suspicious'">{{ t(`st.${e.status}`) }}</span>
          <span class="txt">{{ e.text }}<small v-if="e.reason" class="muted"> · {{ e.reason }}</small></span>
          <button v-if="e.undoable" class="ghost" @click="undo(s, i)">{{ t('btn.undo') }}</button>
        </li>
      </ul>
    </article>
    <FileHistory @count="fileCount = $event" />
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
