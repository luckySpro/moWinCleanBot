<script setup lang="ts">
// 强制升级：required 时不可关闭（无关闭按钮，Escape / 背景点击 / cancel 事件全部拦截）。
import { onMounted, ref } from 'vue'
import { api } from '../api'
import { t } from '../i18n'
import { errText } from '../store'
import type { UpdateStatus } from '../types'

const props = defineProps<{ status: UpdateStatus }>()
const emit = defineEmits<{ close: [] }>()
const dlg = ref<HTMLDialogElement>()
const pct = ref<number | null>(null)
const err = ref('')
const required = props.status.kind === 'required'
const manual = props.status.kind === 'optional' && !!props.status.manual

onMounted(() => dlg.value?.showModal())
function onCancel(e: Event) { if (required) e.preventDefault() }
function later() {
  if (required) return
  if (props.status.kind === 'optional') localStorage.setItem('mo.update.skip', props.status.latest)
  dlg.value?.close()
  emit('close')
}
async function install() {
  err.value = ''
  pct.value = 0
  try { await (await api()).installUpdate((p) => (pct.value = p)) } catch (e) { err.value = errText(e); pct.value = null }
}
async function page() { await (await api()).openDownloadPage() }
</script>

<template>
  <dialog ref="dlg" class="upd" :class="{ required }" @cancel="onCancel" @keydown.esc="onCancel">
    <template v-if="status.kind === 'required'">
      <h2>{{ t('up.required.title') }}</h2>
      <p>{{ t('up.required.body', { cur: status.current, min: status.minimum }) }}</p>
      <p class="notes">{{ status.notes }}</p>
    </template>
    <template v-else-if="status.kind === 'optional'">
      <h2>{{ t('up.optional.title', { v: status.latest }) }}</h2>
      <p class="notes">{{ status.notes }}</p>
    </template>
    <div v-if="pct !== null" class="bar"><b :style="{ width: pct + '%' }" /></div>
    <p v-if="pct !== null" class="muted">{{ t('up.installing') }} {{ pct }}%</p>
    <p v-if="err" class="err">{{ err }}</p>
    <div class="actions">
      <button :class="{ primary: manual }" @click="page">{{ t('up.download') }}</button>
      <button v-if="!required" @click="later">{{ t('up.later') }}</button>
      <button v-if="!manual" class="primary" :disabled="pct !== null && !err" @click="install">{{ t('up.install') }}</button>
    </div>
  </dialog>
</template>

<style scoped>
.upd { border: 1px solid var(--line-strong); border-radius: 16px; background: var(--surface); color: var(--text); padding: 20px 22px; max-width: min(440px, 92vw); }
.upd::backdrop { background: rgba(0, 0, 0, .55); }
.notes { white-space: pre-wrap; max-height: 240px; overflow: auto; background: var(--inset); border-radius: 8px; padding: 8px 10px; color: var(--text-2); }
.actions { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; margin-top: 12px; }
.bar { height: 6px; border-radius: 3px; background: var(--line); overflow: hidden; }
.bar b { display: block; height: 100%; background: var(--accent); }
.err { color: var(--danger); }
</style>
