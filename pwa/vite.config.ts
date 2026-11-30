import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'

export default defineConfig({
  plugins: [react(), tailwindcss()],
  base: './',
  resolve: {
    // Shared desktop modules (../src) must resolve React from pwa/node_modules (CI installs only pwa deps).
    dedupe: ['react', 'react-dom', 'lucide-react'],
  },
  build: {
    outDir: '../src-tauri/src/remote/dist',
    emptyOutDir: true,
  },
  server: {
    port: 5174,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:4040',
        changeOrigin: true,
        ws: true,
      },
    },
  },
})

