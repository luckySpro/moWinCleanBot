import { createApp } from 'vue'
import App from './App.vue'
import { ApiError } from './api'
import { say } from './util'
import './styles.css'

const saved = localStorage.getItem('mowin-admin-theme')
const dark = saved ? saved === 'dark' : matchMedia('(prefers-color-scheme: dark)').matches
document.documentElement.dataset.theme = dark ? 'dark' : 'light'

// 页面加载接口失败时给出提示，不停在「加载中」没有解释；401 由登录页处理
function report(e: unknown) {
  if (e instanceof ApiError && e.status === 401) return
  console.error(e)
  say(e instanceof Error ? e.message : String(e), 'err')
}
const app = createApp(App)
app.config.errorHandler = report
window.addEventListener('unhandledrejection', (e) => { e.preventDefault(); report(e.reason) })
app.mount('#app')
