import { reactive, watch } from 'vue'

export interface Settings {
  theme: 'dark' | 'light'
  restorePoint: boolean
  protectWindowed: boolean
  autoFloat: boolean
  /** 打开即自动挂起后台流氓进程 */
  autoBoost: boolean
  trusted: string[]
}

export const DEFAULTS: Settings = { theme: 'dark', restorePoint: true, protectWindowed: true, autoFloat: true, autoBoost: true, trusted: [] }

function load(): Settings {
  try {
    const raw = JSON.parse(localStorage.getItem('mo.settings') ?? '{}')
    return { ...DEFAULTS, ...raw, trusted: Array.isArray(raw.trusted) ? raw.trusted.filter((x: unknown) => typeof x === 'string') : [] }
  } catch {
    return { ...DEFAULTS, trusted: [] }
  }
}

export const settings = reactive<Settings>(load())
const q = new URLSearchParams(location.search).get('theme')
if (q === 'light' || q === 'dark') settings.theme = q

export function applyTheme() { document.documentElement.dataset.theme = settings.theme }
watch(settings, (s) => { localStorage.setItem('mo.settings', JSON.stringify(s)); applyTheme() }, { deep: true })

// 悬浮窗是独立窗口：主窗口改了皮肤后跟着变
window.addEventListener('storage', (e) => {
  if (e.key === 'mo.settings') Object.assign(settings, load())
})

export function resetSettings() { Object.assign(settings, { ...DEFAULTS, trusted: [] }) }

/** 通配符匹配（不区分大小写，只支持 *），用于「我信任的程序」。 */
export function isTrusted(path: string | undefined): boolean {
  if (!path) return false
  return settings.trusted.some((pat) => {
    const re = new RegExp('^' + pat.replace(/[.+?^${}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*') + '$', 'i')
    return re.test(path)
  })
}

/** 校验一条信任规则：非空、不重复、不是整盘通配。 */
export function validateTrusted(p: string): string | null {
  const v = p.trim()
  if (!v) return 'empty'
  if (settings.trusted.some((x) => x.toLowerCase() === v.toLowerCase())) return 'dup'
  if (/^\*$|^[a-z]:\\?\*?$/i.test(v)) return 'too_broad'
  return null
}
