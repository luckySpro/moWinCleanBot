import { computed, ref } from 'vue'

export type Lang = 'zh-CN' | 'zh-TW' | 'en' | 'ja'
export const LANGS: { id: Lang; label: string }[] = [
  { id: 'zh-CN', label: '简体中文' }, { id: 'zh-TW', label: '繁體中文' }, { id: 'en', label: 'English' }, { id: 'ja', label: '日本語' },
]

const zhCN = {
  app: '墨小净', tagline: 'moCleanBot · 墨家机关小匠，只守不攻',
  'tab.clean': '清理', 'tab.history': '历史', 'tab.settings': '设置',
  'btn.float': '缩到悬浮', 'btn.theme.dark': '深色', 'btn.theme.light': '浅色',
  'step.boost': '急救提速', 'step.scan': '深度分析', 'step.plan': '修复方案', 'step.fix': '执行修复', 'step.done': '完成',
  'say.welcome': '我是墨小净。先帮你把后台的流氓进程挂起（不是结束，随时能恢复），电脑马上就能快起来，然后我再慢慢查启动项、计划任务、服务和浏览器。',
  'say.boost': '下面这些后台进程我建议先挂起。你正在用的软件、系统进程和安全软件我都不会碰。',
  'say.boosted': '已挂起 {n} 个进程。接下来深度分析启动项、计划任务、服务和浏览器。',
  'say.scan': '正在检查：{stage}',
  'say.plan': '发现 {n} 个问题，默认只勾选了确认是恶意的 {c} 项。确认后我来清理，修复前会先建还原点。',
  'say.fix': '正在修复，你可以缩到悬浮窗继续干别的。',
  'say.done': '清理完成！所有修复都能在「历史」里一键撤销。',
  'say.error': '出了点问题：{msg}',
  'btn.start': '开始急救', 'btn.boost': '挂起选中的 {n} 个进程', 'btn.skipBoost': '跳过，直接分析', 'btn.resumeAll': '恢复全部已挂起进程',
  'btn.scan': '开始深度分析', 'btn.fix': '创建还原点并修复 {n} 项', 'btn.fixNoRp': '修复 {n} 项', 'btn.export': '导出报告', 'btn.again': '再查一次',
  'btn.undo': '撤销', 'btn.undoAll': '撤销整次修复', 'btn.save': '保存', 'btn.reset': '恢复默认', 'btn.add': '添加', 'btn.remove': '移除',
  'tile.suspended': '已挂起进程（可恢复）', 'tile.startup': '启动项', 'tile.task': '计划任务', 'tile.browser': '浏览器劫持', 'tile.service': '服务', 'tile.unknown': '待云端分析',
  'cat.process': '进程', 'cat.startup': '启动项', 'cat.task': '计划任务', 'cat.service': '服务', 'cat.browser': '浏览器', 'cat.system': '系统', 'cat.other': '其他',
  'v.malicious': '恶意', 'v.pup': '推广软件', 'v.suspicious': '可疑', 'v.unknown': '待分析', 'v.benign': '正常', 'v.protected': '系统·受保护',
  'd.suspend': '建议挂起', 'd.ask': '你来决定', 'd.keep': '不触碰',
  'note.fix': '文件不会被删除，只移入隔离区；任何修复都能在「历史」里一键撤销。',
  'note.unknown': '本地规则没覆盖的项目会排队，等服务端上线后由 AI 分析，现在不会动它们。',
  'note.blocked': '已被安全策略拦下：',
  'hist.empty': '还没有修复记录。', 'hist.rp': '已建还原点', 'hist.norp': '未建还原点',
  'st.done': '已完成', 'st.failed': '失败', 'st.skipped': '已跳过', 'st.undone': '已撤销',
  'set.appearance': '外观', 'set.theme': '皮肤', 'set.lang': '语言', 'set.safety': '安全', 'set.restorePoint': '修复前创建系统还原点',
  'set.protectWindowed': '急救时保护有窗口的程序（推荐）', 'set.autoFloat': '开始修复后自动缩到悬浮窗',
  'set.trusted': '我信任的程序', 'set.trustedHint': '填写路径或通配符（如 C:\\Tools\\*）。命中的项目会标为「已信任」且不勾选。',
  'set.trustedPh': '例如 C:\\Program Files\\MyTool\\*', 'set.about': '关于', 'set.version': '版本 {v} · 规则包 {r}',
  'set.checkUpdate': '检查更新', 'set.demo': '演示模式：当前在浏览器里预览，不会改动任何系统设置。',
  'trusted': '已信任',
  'up.required.title': '需要升级才能继续', 'up.required.body': '当前版本 {cur} 已停止支持，最低需要 {min}。升级只需一分钟，你的修复记录和隔离区都会保留。',
  'up.optional.title': '有新版本 {v}', 'up.install': '升级并重启', 'up.later': '以后再说', 'up.download': '前往下载页面', 'up.uptodate': '已是最新版本',
  'up.unknown': '无法检查更新：{r}', 'up.installing': '正在下载并校验签名…',
  'float.expand': '展开主窗口', 'float.fixing': '正在修复 {d}', 'float.scanning': '正在分析',
  'err.helper': '没有拿到管理员权限，只能查看不能修复。',
}
type Dict = typeof zhCN
type Key = keyof Dict

const zhTW: Dict = {
  ...zhCN,
  tagline: 'moCleanBot · 墨家機關小匠，只守不攻',
  'tab.clean': '清理', 'tab.history': '歷史', 'tab.settings': '設定', 'btn.float': '縮到懸浮', 'btn.theme.dark': '深色', 'btn.theme.light': '淺色',
  'step.boost': '急救提速', 'step.scan': '深度分析', 'step.plan': '修復方案', 'step.fix': '執行修復', 'step.done': '完成',
  'say.welcome': '我是墨小淨。先幫你把背景的流氓程序暫停（不是結束，隨時能恢復），電腦馬上就能快起來，然後我再慢慢查啟動項、排程工作、服務和瀏覽器。',
  'say.boost': '下面這些背景程序我建議先暫停。你正在用的軟體、系統程序和安全軟體我都不會碰。',
  'say.boosted': '已暫停 {n} 個程序。接下來深度分析啟動項、排程工作、服務和瀏覽器。',
  'say.scan': '正在檢查：{stage}', 'say.plan': '發現 {n} 個問題，預設只勾選了確認是惡意的 {c} 項。確認後我來清理，修復前會先建還原點。',
  'say.fix': '正在修復，你可以縮到懸浮窗繼續做別的事。', 'say.done': '清理完成！所有修復都能在「歷史」裡一鍵撤銷。', 'say.error': '出了點問題：{msg}',
  'btn.start': '開始急救', 'btn.boost': '暫停選中的 {n} 個程序', 'btn.skipBoost': '跳過，直接分析', 'btn.resumeAll': '恢復全部已暫停程序',
  'btn.scan': '開始深度分析', 'btn.fix': '建立還原點並修復 {n} 項', 'btn.fixNoRp': '修復 {n} 項', 'btn.export': '匯出報告', 'btn.again': '再查一次',
  'btn.undo': '撤銷', 'btn.undoAll': '撤銷整次修復', 'btn.save': '儲存', 'btn.reset': '恢復預設', 'btn.add': '新增', 'btn.remove': '移除',
  'tile.suspended': '已暫停程序（可恢復）', 'tile.startup': '啟動項', 'tile.task': '排程工作', 'tile.browser': '瀏覽器綁架', 'tile.service': '服務', 'tile.unknown': '待雲端分析',
  'cat.process': '程序', 'cat.startup': '啟動項', 'cat.task': '排程工作', 'cat.service': '服務', 'cat.browser': '瀏覽器', 'cat.system': '系統', 'cat.other': '其他',
  'v.malicious': '惡意', 'v.pup': '推廣軟體', 'v.suspicious': '可疑', 'v.unknown': '待分析', 'v.benign': '正常', 'v.protected': '系統·受保護',
  'd.suspend': '建議暫停', 'd.ask': '由你決定', 'd.keep': '不觸碰',
  'note.fix': '檔案不會被刪除，只移入隔離區；任何修復都能在「歷史」裡一鍵撤銷。', 'note.unknown': '本機規則未涵蓋的項目會排隊，等伺服器上線後由 AI 分析，現在不會動它們。', 'note.blocked': '已被安全策略攔下：',
  'hist.empty': '還沒有修復紀錄。', 'hist.rp': '已建還原點', 'hist.norp': '未建還原點',
  'st.done': '已完成', 'st.failed': '失敗', 'st.skipped': '已略過', 'st.undone': '已撤銷',
  'set.appearance': '外觀', 'set.theme': '佈景', 'set.lang': '語言', 'set.safety': '安全', 'set.restorePoint': '修復前建立系統還原點',
  'set.protectWindowed': '急救時保護有視窗的程式（建議）', 'set.autoFloat': '開始修復後自動縮到懸浮窗',
  'set.trusted': '我信任的程式', 'set.trustedHint': '填寫路徑或萬用字元（如 C:\\Tools\\*）。命中的項目會標為「已信任」且不勾選。',
  'set.trustedPh': '例如 C:\\Program Files\\MyTool\\*', 'set.about': '關於', 'set.version': '版本 {v} · 規則包 {r}', 'set.checkUpdate': '檢查更新',
  'set.demo': '展示模式：目前在瀏覽器中預覽，不會變更任何系統設定。', trusted: '已信任',
  'up.required.title': '需要升級才能繼續', 'up.required.body': '目前版本 {cur} 已停止支援，最低需要 {min}。升級只需一分鐘，修復紀錄和隔離區都會保留。',
  'up.optional.title': '有新版本 {v}', 'up.install': '升級並重新啟動', 'up.later': '稍後再說', 'up.download': '前往下載頁面', 'up.uptodate': '已是最新版本',
  'up.unknown': '無法檢查更新：{r}', 'up.installing': '正在下載並驗證簽章…', 'float.expand': '展開主視窗', 'float.fixing': '正在修復 {d}', 'float.scanning': '正在分析',
  'err.helper': '沒有取得管理員權限，只能檢視不能修復。',
}

const en: Dict = {
  ...zhCN,
  app: 'moCleanBot', tagline: 'A Mohist automaton: defends, never attacks',
  'tab.clean': 'Clean', 'tab.history': 'History', 'tab.settings': 'Settings', 'btn.float': 'Float', 'btn.theme.dark': 'Dark', 'btn.theme.light': 'Light',
  'step.boost': 'Quick boost', 'step.scan': 'Deep scan', 'step.plan': 'Plan', 'step.fix': 'Repair', 'step.done': 'Done',
  'say.welcome': "I'm moCleanBot. First I pause rogue background processes (paused, not killed, so you can resume them), then I check startup items, scheduled tasks, services and browsers.",
  'say.boost': "I suggest pausing these background processes. Apps you're using, system processes and security software stay untouched.",
  'say.boosted': 'Paused {n} processes. Next: startup items, tasks, services and browsers.',
  'say.scan': 'Checking: {stage}', 'say.plan': 'Found {n} issues. Only the {c} confirmed-malicious ones are ticked. A restore point is created before repairing.',
  'say.fix': 'Repairing. You can shrink me to a floating window.', 'say.done': 'All clean! Every repair can be undone from History.', 'say.error': 'Something went wrong: {msg}',
  'btn.start': 'Start quick boost', 'btn.boost': 'Pause {n} selected', 'btn.skipBoost': 'Skip to scan', 'btn.resumeAll': 'Resume all paused',
  'btn.scan': 'Start deep scan', 'btn.fix': 'Create restore point and fix {n}', 'btn.fixNoRp': 'Fix {n}', 'btn.export': 'Export report', 'btn.again': 'Scan again',
  'btn.undo': 'Undo', 'btn.undoAll': 'Undo whole repair', 'btn.save': 'Save', 'btn.reset': 'Reset to default', 'btn.add': 'Add', 'btn.remove': 'Remove',
  'tile.suspended': 'Paused (resumable)', 'tile.startup': 'Startup items', 'tile.task': 'Scheduled tasks', 'tile.browser': 'Browser hijacks', 'tile.service': 'Services', 'tile.unknown': 'Awaiting cloud',
  'cat.process': 'Process', 'cat.startup': 'Startup', 'cat.task': 'Task', 'cat.service': 'Service', 'cat.browser': 'Browser', 'cat.system': 'System', 'cat.other': 'Other',
  'v.malicious': 'Malicious', 'v.pup': 'Adware', 'v.suspicious': 'Suspicious', 'v.unknown': 'Unknown', 'v.benign': 'Clean', 'v.protected': 'System · protected',
  'd.suspend': 'Pause', 'd.ask': 'Your call', 'd.keep': 'Keep',
  'note.fix': 'Files are quarantined, never deleted. Every repair can be undone from History.', 'note.unknown': 'Items no local rule covers are queued for AI analysis once the server is live. They are left alone for now.', 'note.blocked': 'Blocked by safety policy: ',
  'hist.empty': 'No repairs yet.', 'hist.rp': 'Restore point created', 'hist.norp': 'No restore point',
  'st.done': 'Done', 'st.failed': 'Failed', 'st.skipped': 'Skipped', 'st.undone': 'Undone',
  'set.appearance': 'Appearance', 'set.theme': 'Theme', 'set.lang': 'Language', 'set.safety': 'Safety', 'set.restorePoint': 'Create a system restore point before repairing',
  'set.protectWindowed': 'Protect apps with visible windows during quick boost (recommended)', 'set.autoFloat': 'Shrink to floating window when repairing',
  'set.trusted': 'Programs I trust', 'set.trustedHint': 'Paths or wildcards (e.g. C:\\Tools\\*). Matching items are marked Trusted and unticked.',
  'set.trustedPh': 'e.g. C:\\Program Files\\MyTool\\*', 'set.about': 'About', 'set.version': 'Version {v} · Rules {r}', 'set.checkUpdate': 'Check for updates',
  'set.demo': 'Demo mode: previewing in a browser. No system settings are changed.', trusted: 'Trusted',
  'up.required.title': 'Update required', 'up.required.body': 'Version {cur} is no longer supported; {min} or later is required. Your history and quarantine are kept.',
  'up.optional.title': 'Version {v} is available', 'up.install': 'Update and restart', 'up.later': 'Later', 'up.download': 'Open download page', 'up.uptodate': 'You are up to date',
  'up.unknown': 'Could not check for updates: {r}', 'up.installing': 'Downloading and verifying signature…', 'float.expand': 'Open main window', 'float.fixing': 'Repairing {d}', 'float.scanning': 'Scanning',
  'err.helper': 'Administrator rights were not granted. You can view but not repair.',
}

const ja: Dict = {
  ...en,
  app: '墨小浄', tagline: '墨家のからくり職人。守るだけ、攻めない',
  'tab.clean': 'クリーン', 'tab.history': '履歴', 'tab.settings': '設定', 'btn.float': 'フロート', 'btn.theme.dark': 'ダーク', 'btn.theme.light': 'ライト',
  'step.boost': '応急高速化', 'step.scan': '詳細分析', 'step.plan': '修復プラン', 'step.fix': '修復', 'step.done': '完了',
  'say.welcome': '墨小浄です。まず不審なバックグラウンドプロセスを一時停止します（終了ではなく、いつでも再開できます）。その後スタートアップ、タスク、サービス、ブラウザーを調べます。',
  'say.boost': 'これらのバックグラウンドプロセスを一時停止することをおすすめします。使用中のアプリ、システム、セキュリティソフトには触れません。',
  'say.boosted': '{n} 個のプロセスを一時停止しました。次はスタートアップ、タスク、サービス、ブラウザーです。',
  'say.scan': '確認中：{stage}', 'say.plan': '{n} 件の問題を検出。悪意が確定した {c} 件だけにチェックを入れています。修復前に復元ポイントを作成します。',
  'say.fix': '修復中です。フロートウィンドウに縮小できます。', 'say.done': '完了しました！修復はすべて「履歴」から元に戻せます。', 'say.error': '問題が発生しました：{msg}',
  'btn.start': '応急処置を開始', 'btn.boost': '選択した {n} 個を一時停止', 'btn.skipBoost': 'スキップして分析', 'btn.resumeAll': 'すべて再開',
  'btn.scan': '詳細分析を開始', 'btn.fix': '復元ポイントを作成して {n} 件修復', 'btn.fixNoRp': '{n} 件修復', 'btn.export': 'レポート出力', 'btn.again': 'もう一度',
  'btn.undo': '元に戻す', 'btn.undoAll': 'まとめて元に戻す', 'btn.save': '保存', 'btn.reset': '既定に戻す', 'btn.add': '追加', 'btn.remove': '削除',
  'tile.suspended': '一時停止中（再開可）', 'tile.startup': 'スタートアップ', 'tile.task': 'タスク', 'tile.browser': 'ブラウザー乗っ取り', 'tile.service': 'サービス', 'tile.unknown': 'クラウド待ち',
  'cat.process': 'プロセス', 'cat.startup': 'スタートアップ', 'cat.task': 'タスク', 'cat.service': 'サービス', 'cat.browser': 'ブラウザー', 'cat.system': 'システム', 'cat.other': 'その他',
  'v.malicious': '悪意', 'v.pup': 'アドウェア', 'v.suspicious': '不審', 'v.unknown': '未判定', 'v.benign': '正常', 'v.protected': 'システム・保護',
  'd.suspend': '一時停止', 'd.ask': 'お任せ', 'd.keep': '触らない',
  'note.fix': 'ファイルは削除せず隔離します。修復はすべて「履歴」から元に戻せます。', 'note.unknown': 'ローカル規則にない項目はサーバー公開後に AI が分析します。今は変更しません。', 'note.blocked': '安全ポリシーで阻止：',
  'hist.empty': '修復履歴はまだありません。', 'hist.rp': '復元ポイント作成済み', 'hist.norp': '復元ポイントなし',
  'st.done': '完了', 'st.failed': '失敗', 'st.skipped': 'スキップ', 'st.undone': '取り消し済み',
  'set.appearance': '外観', 'set.theme': 'テーマ', 'set.lang': '言語', 'set.safety': '安全', 'set.restorePoint': '修復前にシステムの復元ポイントを作成',
  'set.protectWindowed': '応急処置でウィンドウのあるアプリを保護（推奨）', 'set.autoFloat': '修復開始時にフロートウィンドウへ縮小',
  'set.trusted': '信頼するプログラム', 'set.trustedHint': 'パスまたはワイルドカード（例 C:\\Tools\\*）。一致した項目は「信頼済み」となりチェックされません。',
  'set.trustedPh': '例 C:\\Program Files\\MyTool\\*', 'set.about': 'このアプリについて', 'set.version': 'バージョン {v} · ルール {r}', 'set.checkUpdate': '更新を確認',
  'set.demo': 'デモモード：ブラウザーでプレビュー中。システムは変更しません。', trusted: '信頼済み',
  'up.required.title': '更新が必要です', 'up.required.body': 'バージョン {cur} はサポート終了です。{min} 以上が必要です。履歴と隔離ファイルは保持されます。',
  'up.optional.title': '新しいバージョン {v}', 'up.install': '更新して再起動', 'up.later': '後で', 'up.download': 'ダウンロードページを開く', 'up.uptodate': '最新です',
  'up.unknown': '更新を確認できません：{r}', 'up.installing': 'ダウンロードして署名を検証中…', 'float.expand': 'メインを開く', 'float.fixing': '修復中 {d}', 'float.scanning': '分析中',
  'err.helper': '管理者権限が得られませんでした。閲覧のみ可能です。',
}

const dicts: Record<Lang, Dict> = { 'zh-CN': zhCN, 'zh-TW': zhTW, en, ja }

function detect(): Lang {
  const saved = localStorage.getItem('mo.lang') as Lang | null
  if (saved && saved in dicts) return saved
  const n = navigator.language
  if (/^zh-(TW|HK|MO|Hant)/i.test(n)) return 'zh-TW'
  if (n.startsWith('zh')) return 'zh-CN'
  if (n.startsWith('ja')) return 'ja'
  return 'en'
}

const q = new URLSearchParams(location.search).get('lang') as Lang | null
export const lang = ref<Lang>(q && q in dicts ? q : detect())
export function setLang(l: Lang) { lang.value = l; localStorage.setItem('mo.lang', l); document.documentElement.lang = l }

const dict = computed(() => dicts[lang.value])
export function t(key: Key, vars: Record<string, string | number> = {}): string {
  return dict.value[key].replace(/\{(\w+)\}/g, (_, k) => String(vars[k] ?? ''))
}
