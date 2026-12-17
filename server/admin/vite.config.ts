import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

// 开发时把接口代理到本地服务端：MOWIN_AI_PROVIDER=mock cargo run -p mowin-server
export default defineConfig({
  base: '/admin/',
  plugins: [vue()],
  clearScreen: false,
  server: {
    port: 5180,
    proxy: { '/admin/api': 'http://127.0.0.1:8080' },
  },
  build: { target: 'es2021', outDir: 'dist', emptyOutDir: true },
})
