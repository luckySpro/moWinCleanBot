<script setup lang="ts">
import { reactive } from 'vue'
import { api } from '../api'
import { run } from '../util'

const props = defineProps<{ path: string; allowTrial?: boolean }>()
const emit = defineEmits<{ done: [] }>()
const g = reactive({ kind: 'credits', amount: 10, note: '' })
async function submit() {
  if (await run(api.post(props.path, { ...g, amount: Number(g.amount) }), '已调整')) { g.note = ''; emit('done') }
}
</script>

<template>
  <form class="row" @submit.prevent="submit">
    <select v-model="g.kind">
      <option value="credits">点数（可为负）</option>
      <option value="subscription">订阅天数</option>
      <option v-if="props.allowTrial" value="trial">免费体验次数</option>
    </select>
    <input v-model.number="g.amount" type="number" style="width:90px" />
    <input v-model="g.note" placeholder="原因（记入流水）" required />
    <button class="primary">发放</button>
  </form>
</template>
