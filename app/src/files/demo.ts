// 演示数据：只在浏览器预览时使用。
import type { FileItem, FileSession, FilesApi, Group, Moved } from './api'

const D = 'C:\\Users\\demo\\'
const day = 86400_000
const base = Date.parse('2026-12-20T10:00:00')
const sleep = (ms: number) => new Promise((r) => setTimeout(r, new URLSearchParams(location.search).has('fast') ? 0 : ms))

function f(rel: string, size: number, age: number, x: Partial<FileItem> = {}): FileItem {
  const path = rel.includes(':') ? rel : D + rel
  const cut = path.lastIndexOf('\\')
  const origin = /WeChat Files/.test(path) ? 'chat' : /\\Downloads\\/.test(path) ? 'download' : /\\Desktop\\/.test(path) ? 'desktop' : 'folder'
  return { path, name: path.slice(cut + 1), dir: path.slice(0, cut), size, modified: base - age * day, origin, copy: false, marks: [], similarity: null, suggested: false, ...x }
}
const MB = 1 << 20
const groups: Group[] = [
  { id: 'g0', kind: 'same', title: '年会现场录像.mp4', hints: [], files: [
    f('D:\\视频\\公司活动\\年会现场录像.mp4', 1840 * MB, 340), f('Downloads\\年会现场录像.mp4', 1840 * MB, 338, { suggested: true }), f('Downloads\\年会现场录像(1).mp4', 1840 * MB, 330, { copy: true, marks: ['(1)'], suggested: true })] },
  { id: 'g1', kind: 'same', title: '产品宣传册.pdf', hints: [], files: [
    f('Documents\\市场部\\产品宣传册.pdf', 86 * MB, 60), f('Desktop\\产品宣传册 - 副本.pdf', 86 * MB, 58, { copy: true, marks: ['副本'], suggested: true }),
    f('Documents\\WeChat Files\\wxid_demo\\FileStorage\\File\\2026-10\\产品宣传册.pdf', 86 * MB, 55)] },
  { id: 'g2', kind: 'same', title: '团队合影.jpg', hints: [], files: [f('Pictures\\2026\\团队合影.jpg', 9 * MB, 90), f('Pictures\\精选\\封面.jpg', 9 * MB, 80)] },
  { id: 'g3', kind: 'version', title: '合作方案', hints: [], files: [
    f('Desktop\\合作方案_最终版.docx', 2.4 * MB, 1, { marks: ['最终版'] }), f('Documents\\项目\\合作方案v3.docx', 2.3 * MB, 4, { marks: ['v3'], similarity: 0.94 }),
    f('Documents\\项目\\合作方案v2.docx', 2.1 * MB, 9, { marks: ['v2'], similarity: 0.81 }), f('Documents\\项目\\合作方案.docx', 1.8 * MB, 15, { similarity: 0.62 })] },
  { id: 'g4', kind: 'version', title: '年度预算', hints: ['order_mismatch'], files: [
    f('Documents\\财务\\年度预算v2.xlsx', 640 * 1024, 2, { marks: ['v2'] }), f('Documents\\财务\\年度预算v3.xlsx', 655 * 1024, 12, { marks: ['v3'], similarity: 0.88 })] },
  { id: 'g5', kind: 'version', title: '销售日报', hints: ['series'], files: [
    f('Documents\\日报\\销售日报20261219.docx', 120 * 1024, 1, { marks: ['20261219'] }), f('Documents\\日报\\销售日报20261218.docx', 118 * 1024, 2, { marks: ['20261218'], similarity: 0.71 })] },
  { id: 'g6', kind: 'name', title: '活动海报.png', hints: [], files: [f('Pictures\\中秋\\活动海报.png', 5 * MB, 95), f('Pictures\\元旦\\活动海报.png', 6 * MB, 350)] },
]
let live: Group[] = []
const sessions: FileSession[] = []
const find = (id: string) => { const s = sessions.find((x) => x.id === id); if (!s) throw new Error('记录不存在'); return s }

export function demoFiles(): FilesApi {
  return {
    async roots() { return [{ path: D + 'Desktop', kind: 'desktop' }, { path: D + 'Downloads', kind: 'downloads' }, { path: D + 'Documents', kind: 'documents' }, { path: D + 'Pictures', kind: 'pictures' }, { path: D + 'Videos', kind: 'videos' }, { path: D + 'Music', kind: 'music' }, { path: 'D:\\', kind: 'drive' }] },
    async pick() { return 'E:\\资料备份' },
    async scan(_r, cb) {
      cb({ stage: 'walk', files: 18240, percent: 0 }); await sleep(700)
      for (const p of [20, 55, 90]) { cb({ stage: 'hash', files: 48216, percent: p }); await sleep(450) }
      cb({ stage: 'compare', files: 48216, percent: 60 }); await sleep(400)
      live = structuredClone(groups)
      return { groups: structuredClone(live), files: 48216, cloudOnly: 37, unreadable: 2, cancelled: false, ms: 38400 }
    },
    async cancel() {},
    async apply(mode, picks) {
      await sleep(700)
      const entries: Moved[] = picks.flatMap((p) => p.remove.map((r) => {
        const x = live.flatMap((g) => g.files).find((y) => y.path === r)!
        return { original: r, stored: '', size: x.size, status: 'done' as const, reason: null }
      }))
      const s: FileSession = { id: `d${sessions.length}`, createdAt: new Date().toISOString(), mode, entries }
      sessions.unshift(s)
      return structuredClone(s)
    },
    async sessions() { return structuredClone(sessions) },
    async undo(id, index) { const s = find(id); s.entries.forEach((e, i) => { if (e.status === 'done' && (index === undefined || index === i)) e.status = 'undone' }); return structuredClone(s) },
    async purge(id) { const s = find(id); s.entries.forEach((e) => { if (e.status === 'done') e.status = 'purged' }); return structuredClone(s) },
    async reveal() {},
  }
}
