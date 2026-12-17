import { reactive } from 'vue'

export function time(t?: number | null): string {
  if (!t) return '—'
  const d = new Date(t * 1000)
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`
}

export function ago(t?: number | null): string {
  if (!t) return '—'
  const s = Date.now() / 1000 - t
  if (s < 60) return '刚刚'
  if (s < 3600) return `${Math.floor(s / 60)} 分钟前`
  if (s < 86400) return `${Math.floor(s / 3600)} 小时前`
  return `${Math.floor(s / 86400)} 天前`
}

export function money(amount: number, currency = 'CNY'): string {
  return currency === 'USD' ? `$${(amount / 100).toFixed(2)}` : `¥${(amount / 100).toFixed(2)}`
}

export const VERDICT: Record<string, string> = {
  malicious: '恶意', pup: '推广软件', tweak: '可优化', suspicious: '可疑', benign: '正常', unknown: '待判定', none: '未判定',
}
export const KSTATUS: Record<string, string> = {
  cache: '判定缓存', provisional: '临时规则', review: '待人工审核', retired: '已下线', none: '未判定',
}
export const RSTATUS: Record<string, string> = {
  draft: '草稿', review: '待审核', gray: '灰度中', published: '已发布', retired: '已下线',
}
export const STEP: Record<string, string> = {
  remove_entry: '删除条目', disable: '禁用', quarantine_target: '隔离文件', suspend_process: '挂起进程',
  kill_process: '结束进程', fix_shortcut: '修复快捷方式', restore_default: '恢复默认值',
  reset_browser_homepage: '重置主页', reset_browser_new_tab: '重置新标签页', reset_browser_search: '重置搜索引擎',
  reset_browser_startup_urls: '重置启动页', set_manual: '服务改为手动', uninstall: '运行官方卸载',
}
export const REC: Record<string, string> = { uninstall: '建议卸载', disable: '建议关闭', keep: '保留', info: '仅提示' }
export const ORDER: Record<string, string> = { pending: '待支付', paid: '已支付', expired: '已过期', refunded: '已退款' }
export const CHANNEL: Record<string, string> = { wechat: '微信支付', alipay: '支付宝', stripe: 'Stripe' }
export const JOB: Record<string, string> = { new: '扣费中', pending: '排队中', running: '分析中', need_evidence: '等待补充证据', done: '已完成', failed: '失败' }

export const toast = reactive<{ text: string; kind: 'ok' | 'err'; n: number }>({ text: '', kind: 'ok', n: 0 })
export function say(text: string, kind: 'ok' | 'err' = 'ok') {
  toast.text = text
  toast.kind = kind
  const n = ++toast.n
  setTimeout(() => { if (toast.n === n) toast.text = '' }, 3500)
}
export async function run<T>(p: Promise<T>, ok?: string): Promise<T | undefined> {
  try {
    const r = await p
    if (ok) say(ok)
    return r
  } catch (e: any) {
    say(e?.message ?? String(e), 'err')
    return undefined
  }
}
