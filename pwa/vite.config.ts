import { defineConfig, type Plugin } from 'vite'
import { X509Certificate } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { request } from 'node:https'
import { homedir } from 'node:os'
import { join } from 'node:path'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'

function voiceTestProxy(): Plugin {
  return {
    name: 'local-voice-test',
    apply: 'serve',
    configureServer(server) {
      if (server.config.mode !== 'voice-test') return
      server.middlewares.use('/voice-local', (req, res) => {
        const host = req.headers.host
        const path = req.url ?? ''
        if (!['::1', '127.0.0.1', '::ffff:127.0.0.1'].includes(req.socket.remoteAddress ?? '') ||
            !host || !/^(localhost|127\.0\.0\.1|\[::1\]):\d+$/.test(host) ||
            req.headers.origin !== 'http://' + host || req.method !== 'POST' ||
            !/^\/v1\/(pair|test(?:\/(save|score))?)(\?.*)?$/.test(path)) {
          res.writeHead(403).end()
          return
        }
        try {
          const ca = readFileSync(join(homedir(), '.cadence', 'voice-test', 'server.pem'))
          const ip = new X509Certificate(ca).subjectAltName?.match(/^IP Address:([\d.]+)$/)?.[1]
          if (!ip) throw Error('Expected the Windows voice test certificate')
          const upstream = request({
            host: ip, port: 8443, path, method: 'POST', ca, agent: false,
            headers: {
              Origin: 'https://localhost',
              Authorization: req.headers.authorization ?? '',
              'Content-Type': req.headers['content-type'] ?? '',
              'Content-Length': req.headers['content-length'] ?? '0',
            },
          }, response => {
            res.writeHead(response.statusCode ?? 502, {
              'Content-Type': 'application/json', 'Cache-Control': 'no-store',
            })
            response.pipe(res)
          })
          upstream.on('error', () => {
            if (!res.headersSent) res.writeHead(502)
            res.end()
          })
          res.on('close', () => upstream.destroy())
          req.pipe(upstream)
        } catch {
          res.writeHead(503).end()
        }
      })
    },
  }
}

export default defineConfig({
  plugins: [react(), tailwindcss(), voiceTestProxy()],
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

