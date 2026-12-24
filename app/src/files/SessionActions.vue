<script setup lang="ts">
// 一次移动之后的两个出口：放回原处，或真正删除以释放空间（需要再确认一次）。
import { computed, ref } from 'vue'
import { filesApi, type FileSession } from './api'
import { ft } from './i18n'

const props = defineProps<{ session: FileSession }>()
const emit = defineEmits<{ change: [FileSession]; error: [string] }>()
const sure = ref(false)
const busy = ref(false)
const held = computed(() => props.session.entries.filter((e) => e.status === 'done').length)
async function go(op: 'undo' | 'purge') {
  busy.value = true
  try { emit('change', await (await filesApi())[op](props.session.id)) } catch (e) { emit('error', e instanceof Error ? e.message : String(e)) } finally { busy.value = false; sure.value = false }
}
</script>

<template>
  <div v-if="held" class="acts">
    <template v-if="sure">
      <button class="ghost" :disabled="busy" @click="sure = false">{{ ft('back') }}</button>
      <button class="danger" :disabled="busy" @click="go('purge')">{{ ft('purgeSure', { n: held }) }}</button>
    </template>
    <template v-else>
      <button :disabled="busy" @click="go('undo')">{{ ft('undo') }}</button>
      <button v-if="session.mode === 'hold'" :disabled="busy" @click="sure = true">{{ ft('purge') }}</button>
    </template>
  </div>
</template>

<style scoped>
.acts { display: flex; gap: 8px; flex-wrap: wrap; }
</style>
