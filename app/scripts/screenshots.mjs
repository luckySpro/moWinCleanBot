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
  await p.getByText('查看体检结果').first().waitFor()
  await p.getByText('深度体检完成').waitFor()
  await sleep(300)
  await shot(p, `app-boost-${theme}`)
  await p.locator('.dock').getByRole('button', { name: '查看体检结果' }).click()
  await p.getByText('电脑健康分').waitFor()
  await shot(p, `app-results-${theme}`)
  if (theme === 'dark') {
    await p.locator('.card', { hasText: '系统服务优化' }).click()
    await p.getByRole('dialog').waitFor(); await sleep(150)
    await shot(p, 'app-drawer-dark')
    await p.keyboard.press('Escape')
    await p.locator('.dock').getByRole('button', { name: /一键处理/ }).click()
    await p.getByText('处理完成').first().waitFor(); await sleep(150)
    await shot(p, 'app-done-dark')
    await p.getByRole('button', { name: '历史' }).first().click(); await sleep(150)
    await shot(p, 'app-history-dark')
    await p.getByRole('button', { name: '设置' }).first().click(); await sleep(150)
    await shot(p, 'app-settings-dark')
  }
  await p.context().close()
}
{ // 关闭自动提速时的首屏
  const p = await page(1180, 760, 'dark', '&noboost')
  await sleep(200)
  await shot(p, 'app-start-dark')
  await p.context().close()
}
for (const [theme, w, h, tag] of [['dark', 1180, 760, 'dark'], ['light', 1180, 760, 'light'], ['dark', 420, 860, 'narrow-dark']]) { // 文件整理
  const p = await page(w, h, theme, '&noboost&tab=files')
  await p.getByText('查找范围').waitFor(); await sleep(150)
  if (tag === 'dark') await shot(p, 'app-files-start-dark')
  await click(p, '开始查找')
  await p.getByRole('tab').first().waitFor(); await sleep(150)
  await shot(p, `app-files-same-${tag}`)
  if (tag === 'dark') {
    await p.getByRole('tab', { name: /多个版本/ }).click()
    await click(p, '较旧版本'); await sleep(150)
    await shot(p, 'app-files-version-dark')
    await click(p, '收进「旧版本」文件夹')
    await p.getByRole('status').waitFor()
    await p.getByRole('tab', { name: /内容相同/ }).click()
    await click(p, '移到暂存区')
    await p.getByText('释放空间').first().waitFor(); await sleep(150)
    await shot(p, 'app-files-done-dark')
    await click(p, '历史'); await sleep(150)
    await shot(p, 'app-files-history-dark')
  }
  await p.context().close()
}
{ // 窄屏
  const p = await page(420, 860, 'dark')
  await p.getByText('深度体检完成').waitFor(); await sleep(200)
  await shot(p, 'app-narrow-boost-dark')
  await p.locator('.dock').getByRole('button', { name: '查看体检结果' }).click()
  await p.getByText('电脑健康分').waitFor()
  await shot(p, 'app-narrow-dark')
  await p.context().close()
}
{ // 强制升级
  const p = await page(1180, 760, 'dark', '&update=required&noboost')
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
