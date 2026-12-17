<script setup lang="ts">
import { computed } from 'vue'
const props = withDefaults(defineProps<{ total: number; size?: number }>(), { size: 50 })
const page = defineModel<number>({ required: true })
const pages = computed(() => Math.max(1, Math.ceil(props.total / props.size)))
</script>

<template>
  <div v-if="pages > 1" class="row">
    <button :disabled="page <= 0" @click="page--">上一页</button>
    <span class="muted">第 {{ page + 1 }} / {{ pages }} 页</span>
    <button :disabled="page + 1 >= pages" @click="page++">下一页</button>
  </div>
</template>
