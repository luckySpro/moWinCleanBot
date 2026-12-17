// 演示后端：浏览器预览和截图用。不触碰系统，全部数据为虚构样例。
import type { Api } from './api'
import type { BoostItem, PlanItem, RunState, Session } from './types'

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
const fast = () => new URLSearchParams(location.search).has('fast')

const boost: BoostItem[] = [
  { pid: 4120, name: 'PopNews.exe', path: '%AppData%\\PopNews\\PopNews.exe', decision: 'suspend', reason: '无签名 · 位于用户可写目录 · 后台无窗口', cpu: 23.4 },
  { pid: 5532, name: 'run.exe', path: '%AppData%\\kx8\\run.exe', decision: 'suspend', reason: '无签名 · 由伪装成微软的计划任务启动', cpu: 31.0 },
  { pid: 6108, name: 'DriverBoost.exe', path: 'C:\\Program Files\\DriverBoost\\DriverBoost.exe', decision: 'ask', reason: '有签名但常驻推广，可能是你自己装的', cpu: 6.2 },
  { pid: 7012, name: 'zhuomian_tq.exe', path: '%LocalAppData%\\Weather\\zhuomian_tq.exe', decision: 'suspend', reason: '无签名 · 后台无窗口 · 注入了 explorer.exe', cpu: 12.8 },
  { pid: 2216, name: 'WeChat.exe', path: 'C:\\Program Files\\Tencent\\WeChat\\WeChat.exe', decision: 'keep', reason: '你正在使用（有可见窗口）', cpu: 2.1, windowed: true },
  { pid: 1308, name: 'MsMpEng.exe', path: 'C:\\ProgramData\\Microsoft\\Windows Defender\\MsMpEng.exe', decision: 'keep', reason: '安全软件，始终保护', cpu: 3.3 },
  { pid: 912, name: 'svchost.exe', path: 'C:\\Windows\\System32\\svchost.exe', decision: 'keep', reason: '系统关键进程', cpu: 1.0 },
]

const plan: PlanItem[] = [
  { id: 'f1', category: 'browser', name: 'Edge 主页被改为 hao***.com', location: 'HKLM\\SOFTWARE\\Policies\\Microsoft\\Edge · HomepageLocation', verdict: 'malicious', confidence: 0.97, source: '规则 R-BH-0021', reason: '浏览器策略被写入推广主页，并锁定不可修改', actions: [{ kind: 'remove_browser_policy', text: '删除策略 HomepageLocation', destructive: false }, { kind: 'reset_browser_setting', text: '重置 Edge 主页', destructive: false }], blocked: [], checked: true, protected: false },
  { id: 'f2', category: 'browser', name: 'Chrome 快捷方式被追加网址', location: '桌面\\Google Chrome.lnk', target: 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe', verdict: 'malicious', confidence: 0.95, source: '规则 R-BH-0003', reason: '快捷方式参数末尾附加了 http://hao***.com', actions: [{ kind: 'fix_shortcut_args', text: '去掉快捷方式后面的网址参数', destructive: false }], blocked: [], checked: true, protected: false },
  { id: 'f3', category: 'task', name: '\\Microsoft\\Windows\\UpdateSvcX（伪装微软）', location: '计划任务', target: '%AppData%\\kx8\\run.exe', verdict: 'malicious', confidence: 0.93, source: '规则 R-TK-0007', reason: '放在 \\Microsoft\\ 目录下却启动用户目录里的无签名程序，每 30 分钟一次', actions: [{ kind: 'delete_task', text: '删除计划任务（已备份 XML，可撤销）', destructive: true }, { kind: 'quarantine_file', text: '把 run.exe 移入隔离区', destructive: true }], blocked: [], checked: true, protected: false },
  { id: 'f4', category: 'startup', name: 'PopNews', location: 'HKCU\\…\\CurrentVersion\\Run', target: '%AppData%\\PopNews\\PopNews.exe', signer: '某网络科技有限公司', verdict: 'pup', confidence: 0.88, source: '规则 R-RK-0012', reason: '弹窗新闻推广，2,314 台设备的用户选择了清理', actions: [{ kind: 'delete_reg_value', text: '删除启动项（已备份，可撤销）', destructive: true }], blocked: [], checked: false, protected: false },
  { id: 'f5', category: 'service', name: 'DriverBoostSvc', location: '服务 · 自动启动', target: 'C:\\Program Files\\DriverBoost\\svc.exe', signer: 'DriverBoost Ltd', verdict: 'suspicious', confidence: 0.62, source: '启发式', reason: '驱动更新工具，可能是你自己装的', actions: [{ kind: 'disable_service', text: '把服务改为禁用', destructive: false }], blocked: [], checked: false, protected: false },
  { id: 'f6', category: 'process', name: 'svchost.exe（注入模块 a1b2.dll）', location: 'PID 912', target: 'C:\\Users\\me\\AppData\\Local\\Temp\\a1b2.dll', verdict: 'malicious', confidence: 0.9, source: '规则 R-AI-0002', reason: '系统进程不会被结束：断开注入来源 AppInit_DLLs，重启后生效', actions: [{ kind: 'restore_reg_value', text: 'AppInit_DLLs 恢复为空', destructive: false }], blocked: ['结束 svchost.exe（系统关键进程，安全策略拦截）'], checked: true, protected: true },
  { id: 'f7', category: 'startup', name: 'kx8_helper', location: '启动文件夹', target: '%AppData%\\kx8\\helper.exe', verdict: 'unknown', confidence: 0, source: '本地规则未覆盖', reason: '没有匹配的规则，等待云端分析（服务端第二期上线）', actions: [], blocked: [], checked: false, protected: false },
]

const sessions: Session[] = []

function chan() {
  try { return new BroadcastChannel('mocleanbot-run') } catch { return null }
}
const bc = chan()

export function demoApi(): Api {
  return {
    isDemo: true,
    async start() { await sleep(fast() ? 0 : 300); return { helperVersion: '0.1.0', rulepack: '2026.12.17-1', elevated: true, demo: true } },
    async boostPlan() { await sleep(fast() ? 0 : 600); return structuredClone(boost) },
    async suspend(pids) { await sleep(fast() ? 0 : 500); return { ok: pids, failed: [] } },
    async resume(pids) { await sleep(fast() ? 0 : 300); return { ok: pids, failed: [] } },
    async scan(onProgress) {
      const stages = ['进程与注入模块', '启动项', '计划任务', '服务', '浏览器', 'hosts 与代理']
      for (let i = 0; i < stages.length; i++) {
        onProgress({ stage: stages[i], found: Math.round((i + 1) * 1.2), percent: Math.round(((i + 1) / stages.length) * 100) })
        await sleep(fast() ? 0 : 450)
      }
      return structuredClone(plan)
    },
    async execute(label, ids, restorePoint) {
      await sleep(fast() ? 0 : 1200)
      const s: Session = {
        id: `s${Date.now()}`, label, createdAt: new Date().toISOString(), restorePoint: restorePoint ? true : null,
        entries: plan.filter((p) => ids.includes(p.id)).flatMap((p) => p.actions.map((a) => ({ text: a.text, status: 'done' as const, undoable: true }))),
      }
      sessions.unshift(s)
      return structuredClone(s)
    },
    async undo(sessionId, index) {
      const s = sessions.find((x) => x.id === sessionId)
      if (!s) throw new Error('会话不存在')
      s.entries.forEach((e, i) => { if (index === undefined || index === i) { e.status = 'undone'; e.undoable = false } })
      return structuredClone(s)
    },
    async sessions() { return structuredClone(sessions) },
    async checkUpdate() {
      const q = new URLSearchParams(location.search).get('update')
      if (q === 'required') return { kind: 'required', current: '0.1.0', latest: '0.2.0', minimum: '0.2.0', notes: '修复了规则包验签的安全问题，必须升级后才能继续修复。' }
      if (q === 'optional') return { kind: 'optional', current: '0.1.0', latest: '0.1.1', notes: '新增 12 条浏览器劫持规则。' }
      return { kind: 'up_to_date', current: '0.1.0' }
    },
    async installUpdate(onProgress) { for (let p = 0; p <= 100; p += 20) { onProgress(p); await sleep(200) } },
    async openDownloadPage() { window.open('https://github.com/luckySpro/moWinCleanBot/releases/latest', '_blank') },
    async showFloat() { window.open('?view=float', 'mocleanbot-float', 'width=360,height=96') },
    async focusMain() { window.opener?.focus() },
    async broadcast(s: RunState) { bc?.postMessage(s) },
    async onRunState(cb) {
      const h = (e: MessageEvent<RunState>) => cb(e.data)
      bc?.addEventListener('message', h)
      return () => bc?.removeEventListener('message', h)
    },
  }
}
