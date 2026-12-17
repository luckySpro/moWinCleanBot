<script setup lang="ts">
import { ICONS } from '../icons'
defineProps<{ name: string }>()
</script>
<template><span class="ico" aria-hidden="true" v-html="ICONS[name] ?? ''" /></template>
