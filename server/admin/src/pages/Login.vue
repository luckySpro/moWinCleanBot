<script setup lang="ts">
import { ref } from 'vue'
import { api } from '../api'

const emit = defineEmits<{ done: [] }>()
const username = ref('')
const password = ref('')
const err = ref('')
const busy = ref(false)
async function submit() {
  busy.value = true
  err.value = ''
  try {
    await api.post('/login', { username: username.value, password: password.value })
    emit('done')
  } catch (e: any) {
    err.value = e.message
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div class="wrap">
    <form class="card" @submit.prevent="submit">
      <div class="brand"><span class="logo">墨</span><div><h1>墨小净</h1><span class="muted">管理后台</span></div></div>
      <label class="field">用户名<input v-model="username" autocomplete="username" required /></label>
      <label class="field">密码<input v-model="password" type="password" autocomplete="current-password" required /></label>
      <p v-if="err" class="notice err">{{ err }}</p>
      <button class="primary" :disabled="busy">{{ busy ? '登录中…' : '登录' }}</button>
      <p class="muted hint">首次部署请在服务器上运行 <code>mowin-server create-admin 用户名</code> 创建管理员。</p>
    </form>
  </div>
</template>

<style scoped>
.wrap { min-height: 100%; display: grid; place-items: center; padding: 24px; }
form { width: min(380px, 100%); display: flex; flex-direction: column; gap: 14px; padding: 28px; }
.brand { display: flex; gap: 12px; align-items: center; margin-bottom: 8px; }
.brand h1 { margin: 0; }
.logo { width: 44px; height: 44px; border-radius: 12px; display: grid; place-items: center; background: var(--accent); color: var(--on-accent);
  font-family: "Noto Serif SC", serif; font-size: 24px; font-weight: 700; }
.hint { font-size: 12px; margin: 0; }
</style>
