import { createApp } from 'vue'
import App from './App.vue'
import './styles.css'

const saved = localStorage.getItem('mowin-admin-theme')
const dark = saved ? saved === 'dark' : matchMedia('(prefers-color-scheme: dark)').matches
document.documentElement.dataset.theme = dark ? 'dark' : 'light'
createApp(App).mount('#app')
