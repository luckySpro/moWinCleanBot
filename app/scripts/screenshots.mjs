// 用无头 Chromium 打开生产构建（vite preview）+ 演示数据，生成 docs/screenshots 里的真实界面截图，并检查横向溢出。
// 用法：npm run build && npm run screenshots
import { spawn } from 'node:child_process'
import { createRequire } from 'node:module'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const require = createRequire(import.meta.url)
const { chromium } = require('playwright')
const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)))
const out = path.join(root, '..', 'docs', 'screenshots')
const base = 'http://localhost:4173/'

const srv = spawn('npx', ['vite', 'preview', '--port', '4173', '--strictPort'], { cwd: root, stdio: 'ignore' })
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
for (let i = 0; i < 50; i++) { try { await fetch(base); break } catch { await sleep(200) } }

const browser = await chromium.launch()
const overflow = []
async function page(w, h, theme, qs = '') {
  const ctx = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 2, reducedMotion: 'reduce' })
  const p = await ctx.newPage()
  await p.goto(`${base}?fast&lang=zh-CN&theme=${theme}${qs}`)
  return p
}
async function checkOverflow(p, name) {
  const bad = await p.evaluate(() => {
    const r = []
    if (document.documentElement.scrollWidth > document.documentElement.clientWidth) r.push('document')
    for (const el of document.querySelectorAll('body *')) {
      const cs = getComputedStyle(el)
      if (cs.overflowX === 'visible' && el.scrollWidth > el.clientWidth + 1 && el.clientWidth > 0 && !el.closest('svg')) r.push(el.className || el.tagName)
    }
    return r.slice(0, 5)
  })
  if (bad.length) overflow.push(`${name}: ${bad.join(', ')}`)
}
async function shot(p, name) { await checkOverflow(p, name); await p.screenshot({ path: path.join(out, `${name}.png`) }) }
const click = (p, text) => p.getByRole('button', { name: text }).first().click()

for (const theme of ['dark', 'light']) {
  const p = await page(1180, 760, theme)
  await sleep(200)
  if (theme === 'dark') await shot(p, 'app-welcome-dark')
  await click(p, '开始急救'); await p.getByText('PopNews.exe', { exact: true }).waitFor()
  await shot(p, `app-boost-${theme}`)
  await click(p, '挂起选中'); await p.getByText('Edge 主页被改为').first().waitFor()
  await shot(p, `app-plan-${theme}`)
  if (theme === 'dark') {
    await click(p, '创建还原点并修复'); await p.getByRole('button', { name: '再查一次' }).waitFor()
    await shot(p, 'app-done-dark')
    await p.getByRole('tab', { name: '历史' }).click(); await sleep(100)
    await shot(p, 'app-history-dark')
    await p.getByRole('tab', { name: '设置' }).click(); await sleep(100)
    await shot(p, 'app-settings-dark')
  }
  await p.context().close()
}
{ // 窄屏
  const p = await page(420, 860, 'dark')
  await click(p, '开始急救'); await p.getByText('PopNews.exe', { exact: true }).waitFor()
  await click(p, '挂起选中'); await p.getByText('Edge 主页被改为').first().waitFor()
  await shot(p, 'app-narrow-dark')
  await p.context().close()
}
{ // 强制升级
  const p = await page(1180, 760, 'dark', '&update=required')
  await p.getByText('需要升级才能继续').first().waitFor()
  await p.keyboard.press('Escape'); await sleep(150)
  const still = await p.locator('dialog[open]').count()
  if (!still) overflow.push('强制升级弹窗被 Escape 关掉了')
  await shot(p, 'app-update-required-dark')
  await p.context().close()
}
for (const [theme, shape] of [['dark', 'capsule'], ['dark', 'orb'], ['light', 'capsule']]) {
  const p = await page(380, shape === 'orb' ? 120 : 96, theme, `&view=float&shape=${shape}`)
  await p.evaluate(() => { document.body.style.background = document.documentElement.dataset.theme === 'dark' ? '#1A3A5F' : '#8ABCD1' })
  await shot(p, `app-float-${shape}-${theme}`)
  await p.context().close()
}
await browser.close()
srv.kill()
if (overflow.length) { console.error('问题：\n' + overflow.join('\n')); process.exit(1) }
console.log('截图完成，无横向溢出')
