import { createApp } from 'vue'
import './styles/tokens.css'
import './styles/mascot.css'
import { applyTheme } from './settings'
import { lang } from './i18n'
import App from './App.vue'
import FloatView from './components/FloatView.vue'

applyTheme()
document.documentElement.lang = lang.value
const isFloat = new URLSearchParams(location.search).get('view') === 'float'
if (isFloat) document.documentElement.classList.add('float')
createApp(isFloat ? FloatView : App).mount('#app')
