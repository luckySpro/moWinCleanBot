<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { filesApi, type FileSession } from './api'
import { ft, size } from './i18n'
import SessionActions from './SessionActions.vue'

const list = ref<FileSession[]>([])
const err = ref('')
const emit = defineEmits<{ count: [number] }>()
onMounted(async () => {
  try { list.value = await (await filesApi()).sessions() } catch (e) { err.value = String(e) }
  emit('count', list.value.length)
})
const update = (s: FileSession) => { list.value = list.value.map((x) => (x.id === s.id ? s : x)) }
const total = (s: FileSession) => size(s.entries.reduce((a, e) => a + (e.status === 'failed' ? 0 : e.size), 0))
</script>

<template>
  <p v-if="err" class="err" role="alert">{{ err }}</p>
  <article v-for="s in list" :key="s.id" class="sess">
    <header>
      <div><b>{{ ft(s.mode === 'hold' ? 'histHold' : 'histArchive', { n: s.entries.length }) }}</b><div class="muted small">{{ new Date(s.createdAt).toLocaleString() }} · {{ total(s) }}</div></div>
      <SessionActions :session="s" @change="update" @error="err = $event" />
    </header>
    <details>
      <summary class="muted small">{{ ft('detail') }}</summary>
      <ul>
        <li v-for="(e, i) in s.entries" :key="i">
          <span class="tag" :class="e.status === 'done' ? 't-lo' : e.status === 'failed' ? 't-mid' : 't-info'">{{ ft(`s_${e.status}`) }}</span>
          <span class="txt">{{ e.original }}<small v-if="e.reason" class="muted"> · {{ ft(`r_${e.reason}`) }}</small></span>
        </li>
      </ul>
    </details>
  </article>
</template>

<style scoped>
.sess { background: var(--surface); border: 1px solid var(--line); border-radius: 12px; padding: 12px 14px; margin-bottom: 12px; }
header { display: flex; justify-content: space-between; gap: 12px; align-items: center; flex-wrap: wrap; }
.small { font-size: 12px; }
summary { cursor: pointer; margin-top: 6px; }
ul { list-style: none; padding: 0; margin: 8px 0 0; display: grid; gap: 6px; max-height: 320px; overflow: auto; }
li { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: 8px; align-items: center; }
.txt { overflow-wrap: anywhere; min-width: 0; }
.err { color: var(--danger); }
</style>
