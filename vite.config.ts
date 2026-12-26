import { defineConfig, type Plugin } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import net from 'node:net'
import { setTimeout as delay } from 'node:timers/promises'
import { fetchAppleWithQuota } from './src/services/appleQuota.ts'
import { cleanCommitSummary, formatBuildDisplay, type CoreBuildInfo } from './src/core/buildInfo.ts'

const uncHostReachability = new Map<string, { reachable: boolean; checkedAt: number }>()

async function isUncHostReachable(host: string): Promise<boolean> {
  const cached = uncHostReachability.get(host)
  const now = Date.now()
  if (cached && now - cached.checkedAt < 30000) {
    return cached.reachable
  }

  return new Promise((resolve) => {
    const socket = net.createConnection({ host, port: 445, timeout: 350 }, () => {
      socket.destroy()
      uncHostReachability.set(host, { reachable: true, checkedAt: now })
      resolve(true)
    })
    socket.on('error', () => {
      socket.destroy()
      uncHostReachability.set(host, { reachable: false, checkedAt: now })
      resolve(false)
    })
    socket.on('timeout', () => {
      socket.destroy()
      uncHostReachability.set(host, { reachable: false, checkedAt: now })
      resolve(false)
    })
  })
}

const AUDIO_EXTS = new Set([
  '.flac',
  '.dsf',
  '.dff',
  '.alac',
  '.m4a',
  '.mp3',
  '.wav',
  '.ogg',
  '.aac',
  '.aiff',
  '.ape',
  '.opus',
])

function findAudioFilesRecursive(dir: string, maxFiles: number = 100000): string[] {
  const results: string[] = []
  const queue: string[] = [dir]

  while (queue.length > 0 && results.length < maxFiles) {
    const currentDir = queue.shift()!
    let entries: fs.Dirent[] = []
    try {
      entries = fs.readdirSync(currentDir, { withFileTypes: true })
    } catch {
      continue
    }

    for (const entry of entries) {
      if (results.length >= maxFiles) break
      if (
        entry.name.startsWith('.') ||
        entry.name === '$RECYCLE.BIN' ||
        entry.name === 'node_modules' ||
        entry.name === 'System Volume Information'
      ) {
        continue
      }
      const fullPath = path.join(currentDir, entry.name)
      if (entry.isDirectory()) {
        queue.push(fullPath)
      } else if (entry.isFile()) {
        const ext = path.extname(entry.name).toLowerCase()
        if (AUDIO_EXTS.has(ext)) {
          results.push(fullPath)
        }
      }
    }
  }

  return results
}

function getDiskStats(dirPath: string) {
  const winMatch = dirPath.match(/^([A-Za-z]:)/)
  const uncMatch = dirPath.match(/^(\\\\[^\\]+\\[^\\]+)/)
  const driveName = winMatch ? winMatch[1] : uncMatch ? uncMatch[1] : path.parse(dirPath).root || 'Network Share'
  const fileSystem = uncMatch ? 'ZFS' : winMatch ? 'NTFS' : 'APFS'

  try {
    const s = fs.statfsSync(dirPath)
    return {
      totalBytes: s.blocks * s.bsize,
      freeBytes: s.bfree * s.bsize,
      usedBytes: (s.blocks - s.bfree) * s.bsize,
      driveName,
      fileSystem,
    }
  } catch {
    return {
      totalBytes: 3000000000000,
      freeBytes: 1500000000000,
      usedBytes: 1500000000000,
      driveName,
      fileSystem,
    }
  }
}

function normalizeGenreTags(genreInput: any): string[] {
  if (Array.isArray(genreInput)) {
    const list = genreInput.filter(Boolean).map((s) => String(s).trim()).filter(Boolean)
    return list.length > 0 ? list : ['Library Import']
  }
  if (typeof genreInput === 'string' && genreInput.trim()) {
    const list = genreInput.split(/[,;/]+/).map((s) => s.trim()).filter(Boolean)
    return list.length > 0 ? list : ['Library Import']
  }
  return ['Library Import']
}

/**
 * Updates or inserts an 'id3 ' chunk in a RIFF WAVE file without touching or re-encoding the PCM audio stream.
 */
function writeWavId3Tags(filePath: string, tags: any, NodeID3: any): boolean {
  try {
    const buf = fs.readFileSync(filePath)
    if (buf.length < 12) return false

    // Verify RIFF WAVE magic header
    const magic = buf.subarray(0, 4).toString('ascii')
    const format = buf.subarray(8, 12).toString('ascii')
    if (magic !== 'RIFF' || format !== 'WAVE') return false

    const id3Data: Buffer = NodeID3.create(tags)
    if (!id3Data || id3Data.length === 0) return false

    // RIFF chunk header: 'id3 ' + 4-byte LE size + data + pad byte if odd
    const isOdd = id3Data.length % 2 !== 0
    const chunkHeader = Buffer.alloc(8)
    chunkHeader.write('id3 ', 0, 4, 'ascii')
    chunkHeader.writeUInt32LE(id3Data.length, 4)

    const newId3Chunk = Buffer.concat([
      chunkHeader,
      id3Data,
      ...(isOdd ? [Buffer.from([0])] : []),
    ])

    // Scan existing RIFF chunks for an existing 'id3 ' or 'ID3 ' chunk
    let offset = 12
    let existingId3Offset = -1
    let existingId3Size = -1

    while (offset + 8 <= buf.length) {
      const chunkId = buf.subarray(offset, offset + 4).toString('ascii')
      const chunkSize = buf.readUInt32LE(offset + 4)
      const paddedSize = chunkSize + (chunkSize % 2 !== 0 ? 1 : 0)

      if (chunkId.toLowerCase() === 'id3 ') {
        existingId3Offset = offset
        existingId3Size = 8 + paddedSize
      }

      offset += 8 + paddedSize
    }

    let finalBuffer: Buffer
    if (existingId3Offset !== -1) {
      const before = buf.subarray(0, existingId3Offset)
      const after = buf.subarray(existingId3Offset + existingId3Size)
      finalBuffer = Buffer.concat([before, newId3Chunk, after])
    } else {
      finalBuffer = Buffer.concat([buf, newId3Chunk])
    }

    // Update RIFF total size: finalBuffer.length - 8
    if (finalBuffer.length > 0xFFFFFFFF) {
      console.warn(`[writeWavId3Tags] Target WAV file exceeds 4GB RIFF boundary: ${filePath}`)
      return false
    }
    finalBuffer.writeUInt32LE(finalBuffer.length - 8, 4)
    fs.writeFileSync(filePath, finalBuffer)
    return true
  } catch (err) {
    console.warn(`[writeWavId3Tags] Could not write RIFF id3 chunk to ${filePath}:`, err)
    return false
  }
}

function getGeminiApiKey(): string {
  if (process.env.GEMINI_API_KEY) {
    return process.env.GEMINI_API_KEY
  }
  try {
    const envPath = path.resolve(process.cwd(), '.env')
    if (fs.existsSync(envPath)) {
      const content = fs.readFileSync(envPath, 'utf-8')
      const match = content.match(/^\s*GEMINI_API_KEY\s*=\s*(.+)$/m)
      if (match) {
        return match[1].trim().replace(/^["']|["']$/g, '')
      }
    }
  } catch {}
  return ''
}

function getGeminiModel(): string {
  if (process.env.GEMINI_MODEL) {
    return process.env.GEMINI_MODEL
  }
  try {
    const envPath = path.resolve(process.cwd(), '.env')
    if (fs.existsSync(envPath)) {
      const content = fs.readFileSync(envPath, 'utf-8')
      const match = content.match(/^\s*GEMINI_MODEL\s*=\s*(.+)$/m)
      if (match) {
        return match[1].trim().replace(/^["']|["']$/g, '')
      }
    }
  } catch {}
  return 'gemini-3.5-flash-lite'
}

const GEMINI_PACING_INTERVAL_MS = 4000
type GeminiBlock = { reason: string; blockedUntil: number; observedLimit?: string; consecutive: number }
const geminiModels = new Map<string, GeminiBlock>()
let geminiProjectBlock: GeminiBlock | undefined
let geminiQueue = Promise.resolve()
let geminiCredential = ''
let geminiPreferredModel = getGeminiModel().replace(/^models\//, '')
let geminiInFlight: string | null = null
let geminiLastSuccessfulModel: string | null = null
let lastGeminiCallTimestamp = 0

function nextPacificMidnight(now: number): number {
  const formatter = new Intl.DateTimeFormat('en-US', {
    timeZone: 'America/Los_Angeles', year: 'numeric', month: 'numeric', day: 'numeric',
  })
  const localDate = formatter.format(now)
  let low = now
  let high = now + 26 * 60 * 60_000
  while (high - low > 1) {
    const mid = Math.floor((low + high) / 2)
    if (formatter.format(mid) === localDate) low = mid
    else high = mid
  }
  return high
}

function recordGeminiBlock(model: string, status: number, headers: Headers, data: any) {
  const now = Date.now()
  const details: any[] = Array.isArray(data?.error?.details) ? data.error.details : []
  const violations = details.flatMap(detail =>
    detail?.['@type'] === 'type.googleapis.com/google.rpc.QuotaFailure' && Array.isArray(detail.violations)
      ? detail.violations : [])
  const quotaName = (v: any) => String(v?.quotaId ?? '') + ' ' + String(v?.quotaMetric ?? '')
  const daily = (v: any) => /per[_ -]?day|daily/i.test(quotaName(v))
  const projectWide = (v: any) => !v?.quotaDimensions?.model &&
    /spend|perproject(?:\s|$)/i.test(quotaName(v)) && !/permodel/i.test(quotaName(v))
  const retry = details.find(detail => detail?.['@type'] === 'type.googleapis.com/google.rpc.RetryInfo')?.retryDelay
  const retryAfter = headers.get('retry-after')
  const headerMs = retryAfter && /^\d+$/.test(retryAfter) ? Number(retryAfter) * 1000 : Date.parse(retryAfter ?? '') - now
  const detailMs = typeof retry === 'string' && /^\d+(\.\d+)?s$/.test(retry) ? Number(retry.slice(0, -1)) * 1000 : 0
  const hint = Math.max(0, Number.isFinite(headerMs) ? headerMs : 0, Number.isFinite(detailMs) ? detailMs : 0)
  const remember = (items: any[], old?: GeminiBlock): GeminiBlock => {
    const isDaily = items.some(daily)
    const minuteQuota = items.map(quotaName).map(name => name.replace(/[_-]/g, '').toLowerCase())
      .find(name => name.includes('perminute') && /token|request/.test(name))
    let reason = 'rate_limit'
    if (status === 404) reason = 'unavailable'
    else if (status === 503) reason = 'overloaded'
    else if (isDaily) reason = 'daily_quota'
    else if (minuteQuota) reason = minuteQuota.includes('token') ? 'tokens_per_minute' : 'requests_per_minute'
    const consecutive = old?.reason === reason ? Math.min(old.consecutive + 1, 5) : 1
    const duration = status === 404 ? 600_000 : status === 503 ? 15_000 : 30_000
    const backoff = duration * 2 ** (consecutive - 1) + Math.random() * 1000
    const estimatedUntil = isDaily ? nextPacificMidnight(now) : now + (consecutive === 1 && hint > 0 ? hint : backoff)
    const limit = items.find(v => /^\d+$/.test(String(v?.quotaValue ?? '')))?.quotaValue
    const block = { reason, consecutive, blockedUntil: Math.min(8.64e15, Math.ceil(Math.max(estimatedUntil, now + hint))),
      observedLimit: limit === undefined ? undefined : String(limit) }
    return old && old.blockedUntil > block.blockedUntil ? old : block
  }
  const shared = violations.filter(projectWide)
  const scoped = violations.filter(v => !projectWide(v))
  if (status === 429 && shared.length) geminiProjectBlock = remember(shared, geminiProjectBlock)
  if (status !== 429 || scoped.length || !shared.length) {
    const block = remember(scoped, geminiModels.get(model))
    geminiModels.set(model, block)
    for (const violation of scoped) {
      const canonical = violation?.quotaDimensions?.model
      if (typeof canonical === 'string') geminiModels.set(canonical.replace(/^models\//, ''), block)
    }
  }
}

interface GeminiCallOptions {
  bodyPayload: any
  timeoutMs?: number
}

interface GeminiCallResult {
  ok: boolean
  status: number
  data?: any
  modelUsed?: string
  pacingDelayMs?: number
  retriesAttempted?: number
  retryAt?: number
  error?: string
}

async function executePacedGeminiCall(
  apiKey: string,
  { bodyPayload, timeoutMs = 12000 }: GeminiCallOptions,
  attemptBudget: number,
  signal: AbortSignal,
): Promise<GeminiCallResult> {
  const deadline = AbortSignal.any([signal, AbortSignal.timeout(timeoutMs)])
  const previous = geminiQueue
  let release!: () => void
  const turn = new Promise<void>(resolve => { release = resolve })
  geminiQueue = previous.then(() => turn)
  let attempts = 0
  let pacingDelayMs = 0
  let lastStatus = 503
  let lastModel: string | undefined
  const wait = async (promise: Promise<void>) => {
    deadline.throwIfAborted()
    let abort!: () => void
    try {
      await Promise.race([promise, new Promise<void>((_, reject) => {
        abort = () => reject(deadline.reason)
        deadline.addEventListener('abort', abort, { once: true })
      })])
      deadline.throwIfAborted()
    } finally {
      deadline.removeEventListener('abort', abort)
    }
  }

  try {
    await wait(previous)
    if (geminiCredential !== apiKey) {
      geminiCredential = apiKey
      geminiModels.clear()
      geminiProjectBlock = undefined
      geminiLastSuccessfulModel = null
    }
    geminiPreferredModel = getGeminiModel().replace(/^models\//, '')
    const candidates = [...new Set([geminiPreferredModel, 'gemini-3.5-flash-lite', 'gemini-3.1-flash-lite'])]
    for (const model of candidates) {
      if (attempts >= attemptBudget) break
      if ((geminiProjectBlock?.blockedUntil ?? 0) > Date.now()) break
      if ((geminiModels.get(model)?.blockedUntil ?? 0) > Date.now()) continue
      const delay = Math.max(0, GEMINI_PACING_INTERVAL_MS - (Date.now() - lastGeminiCallTimestamp))
      if (delay) {
        let timer: ReturnType<typeof setTimeout> | undefined
        try {
          await wait(new Promise(resolve => { timer = setTimeout(resolve, delay) }))
        } finally {
          clearTimeout(timer)
        }
        pacingDelayMs += delay
      }
      deadline.throwIfAborted()
      attempts++
      lastModel = model
      geminiInFlight = model
      lastGeminiCallTimestamp = Date.now()
      const response = await fetch(
        `https://generativelanguage.googleapis.com/v1beta/models/${encodeURIComponent(model)}:generateContent`,
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json', 'x-goog-api-key': apiKey },
          redirect: 'error',
          signal: deadline,
          body: JSON.stringify(bodyPayload),
        },
      )
      lastStatus = response.status
      const data = await response.json().catch(() => null)
      deadline.throwIfAborted()
      geminiInFlight = null
      if (response.ok && data) {
        geminiModels.delete(model)
        geminiProjectBlock = undefined
        const version = (data as { modelVersion?: unknown }).modelVersion
        const servedModel = typeof version === 'string' ? version : model
        geminiLastSuccessfulModel = servedModel
        return { ok: true, status: 200, data, modelUsed: servedModel, pacingDelayMs, retriesAttempted: attempts - 1 }
      }
      if (![429, 503, 404].includes(lastStatus)) break
      recordGeminiBlock(model, lastStatus, response.headers, data)
    }
    const now = Date.now()
    const projectUntil = geminiProjectBlock?.blockedUntil ?? 0
    const eligibleAt = candidates.map(model => Math.max(projectUntil, geminiModels.get(model)?.blockedUntil ?? 0))
    const retryAt = Math.min(...eligibleAt)
    const rateLimited = (projectUntil > now && geminiProjectBlock?.reason !== 'overloaded') ||
      candidates.some(model => {
        const block = geminiModels.get(model)
        return block && block.blockedUntil > now && !['unavailable', 'overloaded'].includes(block.reason)
      })
    const status = lastStatus === 429 || (retryAt > now && rateLimited) ? 429 : lastStatus >= 400 ? lastStatus : 502
    return { ok: false, status, modelUsed: lastModel ?? undefined, pacingDelayMs,
      retriesAttempted: Math.max(0, attempts - 1), retryAt: retryAt > now ? retryAt : undefined,
      error: `Gemini request failed (${status})${retryAt > now ? ` — try again after ${new Date(retryAt).toISOString()}` : ''}` }
  } catch {
    const status = signal.aborted ? 499 : deadline.aborted ? 504 : 502
    return { ok: false, status, modelUsed: lastModel, pacingDelayMs, retriesAttempted: Math.max(0, attempts - 1),
      error: `Gemini request failed (${status})` }
  } finally {
    if (attempts) geminiInFlight = null
    release()
  }
}

function geminiAttemptBudget(req: import('node:http').IncomingMessage): number {
  const query = new URL(req.url || '/', 'http://localhost').searchParams
  if (query.has('singleAttempt')) return 1
  const value = Number(query.get('attemptBudget') ?? 3)
  return Number.isInteger(value) ? Math.min(3, Math.max(1, value)) : 3
}

function geminiRequestSignal(res: import('node:http').ServerResponse): AbortSignal {
  const controller = new AbortController()
  if (res.destroyed) controller.abort()
  else res.once('close', () => controller.abort())
  return controller.signal
}


function localLibraryScannerPlugin(): Plugin {
  return {

    name: 'local-library-scanner',
    configureServer(server) {
      // 1. Real-Time Server-Sent Events (SSE) Streaming Scanner with Parallel SMB Concurrency
      server.middlewares.use('/api/scan-stream', async (req, res) => {
        const url = new URL(req.url || '', `http://${req.headers.host}`)
        const targetPath = url.searchParams.get('path')

        if (!targetPath) {
          res.statusCode = 400
          res.end('Missing ?path= parameter')
          return
        }

        const cleanedPath = targetPath.trim().replace(/^["']+|["']+$/g, '')
        const normalized = path.resolve(cleanedPath)
        if (!fs.existsSync(normalized)) {
          res.statusCode = 404
          res.end(`Directory not found: "${targetPath}"`)
          return
        }

        // Setup SSE Headers
        res.writeHead(200, {
          'Content-Type': 'text/event-stream; charset=utf-8',
          'Cache-Control': 'no-cache, no-transform',
          Connection: 'keep-alive',
          'Access-Control-Allow-Origin': '*',
        })

        let isClosed = false
        req.on('close', () => {
          isClosed = true
        })

        const sendEvent = (event: string, data: any) => {
          if (isClosed) return
          res.write(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`)
        }

        const diskStats = getDiskStats(normalized)

        sendEvent('status', {
          phase: 'discovering',
          message: `Scanning directory structure for audio albums in: ${normalized}...`,
        })

        // Fast discovery of all audio files
        const files = findAudioFilesRecursive(normalized, 100000)

        if (files.length === 0) {
          sendEvent('error', { message: `No supported audio files found in "${normalized}".` })
          res.end()
          return
        }

        sendEvent('discovered', {
          totalFiles: files.length,
          rootPath: normalized,
          diskStats,
          message: `Discovered ${files.length} audio tracks. Beginning high-throughput metadata extraction...`,
        })

        const { parseFile } = await import('music-metadata')
        const startTime = Date.now()
        const discoveredAlbums = new Set<string>()
        const discoveredWorks = new Set<string>()
        const CHUNK_SIZE = 50
        const CONCURRENCY = 16
        let currentChunk: any[] = []
        let lastReportTime = Date.now()
        let processedCount = 0

        async function parseOneFile(filePath: string) {
          try {
            const stat = fs.statSync(filePath)
            const meta = await parseFile(filePath, { skipCovers: true })
            const common = meta.common || {}
            const format = meta.format || {}

            const dir1 = path.basename(path.dirname(filePath))
            const dir2 = path.basename(path.dirname(path.dirname(filePath)))
            let folderName = dir1
            let folderPath = path.dirname(filePath)

            // If immediate parent is a disc folder (e.g. CD 1, Disc 2, Side A) or an artist subfolder
            if (/^(cd\s*\d+|disc\s*\d+|disk\s*\d+|side\s*[a-d]|\d+)$/i.test(dir1)) {
              if (dir2 && !['oriental', 'master', 'music'].includes(dir2.toLowerCase())) {
                folderName = dir2
                folderPath = path.dirname(path.dirname(filePath))
              }
            }

            // Path-based taxonomy detection (Language & Composer from Directory Structure)
            const normalizedPath = filePath.replace(/\\/g, '/')
            let pathLanguage = ''
            if (/\/(hindi|bollywood)\//i.test(normalizedPath)) pathLanguage = 'Hindi'
            else if (/\/(tamil|kollywood)\//i.test(normalizedPath)) pathLanguage = 'Tamil'
            else if (/\/(telugu|tollywood)\//i.test(normalizedPath)) pathLanguage = 'Telugu'
            else if (/\/(malayalam|mollywood)\//i.test(normalizedPath)) pathLanguage = 'Malayalam'
            else if (/\/(kannada|sandalwood)\//i.test(normalizedPath)) pathLanguage = 'Kannada'

            let albumName = common.album
            const isGenericCompilation = Boolean(
              albumName &&
              /^(signature collection|greatest hits|best of|the best of|collection|the very best|definitive|box\s*set|boxset|anthology|compilation|various artists)/i.test(albumName.trim())
            )
            const isFolderClean = Boolean(
              folderName &&
              !['music', 'audio', 'master', 'songs', 'flac', 'wav', 'mp3', 'cd rip'].includes(folderName.toLowerCase()) &&
              !/^(cd\s*\d+|disc\s*\d+|\d+)$/i.test(folderName)
            )

            // If album tag is a generic compilation boxset but physical directory is an album (e.g. Dil Se, Guru, Delhi - 6)
            if (!albumName || (isGenericCompilation && isFolderClean)) {
              albumName = folderName
            }

            if (!albumName) {
              if (
                dir2 &&
                !['oriental', 'master', 'music'].includes(dir2.toLowerCase()) &&
                (dir1.toLowerCase() === 'illayaraja' || /^(cd\s*\d+|disc\s*\d+|side\s*[a-d]|\d+)$/i.test(dir1))
              ) {
                albumName = dir2
              } else {
                albumName = dir1
              }
            }
            const workName = (common as any).work

            if (albumName) discoveredAlbums.add(albumName)
            if (workName) discoveredWorks.add(workName)

            const rawArtist =
              common.artist ||
              (Array.isArray(common.artists) && common.artists[0]) ||
              common.albumartist ||
              (Array.isArray(common.albumartists) && common.albumartists[0]) ||
              (dir2 && !['master', 'music', 'hindi', 'tamil', 'telugu'].includes(dir2.toLowerCase()) ? dir2 : 'Unknown Artist')

            let trackNo = common.track?.no
            if (!trackNo) {
              const match = path.basename(filePath).match(/^(\d+)[\s._-]+/)
              if (match) trackNo = parseInt(match[1], 10)
            }

            // Check for cadence-album.sidecar.json in album directory
            const albumDir = path.dirname(filePath)
            const albumSidecarPath = path.join(albumDir, 'cadence-album.sidecar.json')
            if (fs.existsSync(albumSidecarPath)) {
              try {
                const albData = JSON.parse(fs.readFileSync(albumSidecarPath, 'utf8'))
                if (albData.album) albumName = albData.album
                if (albData.folderName) folderName = albData.folderName
              } catch {}
            }

            // Check if .sidecar.json exists next to this audio file
            let sidecarData: any = null
            const sidecarPath = `${filePath}.sidecar.json`
            if (fs.existsSync(sidecarPath)) {
              try {
                const raw = fs.readFileSync(sidecarPath, 'utf8')
                sidecarData = JSON.parse(raw)
              } catch {}
            }
            const sMeta = sidecarData?.metadata || {}

            const finalTitle = sMeta.title || common.title || path.basename(filePath).replace(/\.[^/.]+$/, '').replace(/^\d+[\s._-]+/, '')
            const finalArtist = sMeta.artist || rawArtist
            const finalAlbum = sMeta.album || albumName
            const finalComposer = sMeta.composer || common.composer || (dir2 && !['master', 'music', 'hindi', 'tamil', 'telugu'].includes(dir2.toLowerCase()) ? dir2 : '')
            const finalYear = sMeta.year || common.year || (common.originalyear as number) || undefined
            const finalTrackNo = sMeta.trackNumber || trackNo
            const finalGenre = normalizeGenreTags(sMeta?.genre ?? common.genre)

            return {
              fileName: path.basename(filePath),
              filePath,
              folderName,
              folderPath,
              fileSize: stat.size,
              lastModified: stat.mtimeMs,
              sidecarStatus: sidecarData ? 'committed' : 'none',
              common: {
                title: finalTitle,
                artist: finalArtist,
                albumartist: common.albumartist || (Array.isArray(common.albumartists) && common.albumartists[0]) || finalArtist,
                album: finalAlbum,
                composer: finalComposer,
                year: finalYear,
                track: { no: finalTrackNo, of: common.track?.of },
                disk: common.disk || { no: 1, of: 1 },
                genre: finalGenre,
                work: workName,
                movement: (common as any).movement,
                opus: (common as any).opus,
                dynamic_range: (common as any).dynamic_range,
                replaygain_track_gain: common.replaygain_track_gain,
                replaygain_track_peak: common.replaygain_track_peak,
                language: sMeta.language || pathLanguage || common.language || (common as any).language || '',
              },
              format: {
                container: format.container || path.extname(filePath).slice(1).toUpperCase(),
                sampleRate: format.sampleRate || 44100,
                bitsPerSample: format.bitsPerSample || 16,
                duration: format.duration || 180,
                lossless: format.lossless ?? true,
              },
            }
          } catch {
            try {
              const stat = fs.statSync(filePath)
              const dir1 = path.basename(path.dirname(filePath))
              const dir2 = path.basename(path.dirname(path.dirname(filePath)))
              let folderName = dir1
              let folderPath = path.dirname(filePath)
              if (/^(cd\s*\d+|disc\s*\d+|disk\s*\d+|side\s*[a-d]|\d+)$/i.test(dir1)) {
                if (dir2 && !['oriental', 'master', 'music'].includes(dir2.toLowerCase())) {
                  folderName = dir2
                  folderPath = path.dirname(path.dirname(filePath))
                }
              }
              let albumName = folderName || 'Unknown Album'

              // Check for cadence-album.sidecar.json
              const albSidecar = path.join(path.dirname(filePath), 'cadence-album.sidecar.json')
              if (fs.existsSync(albSidecar)) {
                try {
                  const albData = JSON.parse(fs.readFileSync(albSidecar, 'utf8'))
                  if (albData.album) albumName = albData.album
                  if (albData.folderName) folderName = albData.folderName
                } catch {}
              }

              // Check for track sidecar
              let sMeta: any = null
              const trkSidecar = `${filePath}.sidecar.json`
              if (fs.existsSync(trkSidecar)) {
                try {
                  sMeta = JSON.parse(fs.readFileSync(trkSidecar, 'utf8'))?.metadata || null
                } catch {}
              }

              const finalTitle = sMeta?.title || path.basename(filePath).replace(/\.[^/.]+$/, '')
              const finalArtist = sMeta?.artist || 'Unknown Artist'
              const finalAlbum = sMeta?.album || albumName

              discoveredAlbums.add(finalAlbum)
              return {
                fileName: path.basename(filePath),
                filePath,
                folderName,
                folderPath,
                fileSize: stat.size,
                lastModified: stat.mtimeMs,
                sidecarStatus: sMeta ? 'committed' : 'none',
                common: {
                  title: finalTitle,
                  artist: finalArtist,
                  album: finalAlbum,
                  composer: sMeta?.composer || '',
                  year: sMeta?.year,
                  track: sMeta?.trackNumber ? { no: sMeta.trackNumber } : undefined,
                  genre: normalizeGenreTags(sMeta?.genre),
                },
                format: {
                  container: path.extname(filePath).slice(1).toUpperCase(),
                  sampleRate: 44100,
                  bitsPerSample: 16,
                  duration: 180,
                  lossless: true,
                },
              }
            } catch {
              return null
            }
          }
        }

        for (let i = 0; i < files.length; i += CONCURRENCY) {
          if (isClosed) break
          const batch = files.slice(i, i + CONCURRENCY)
          const results = await Promise.all(batch.map((f) => parseOneFile(f)))

          for (let j = 0; j < results.length; j++) {
            const item = results[j]
            if (item) currentChunk.push(item)
          }

          processedCount += batch.length
          const now = Date.now()
          const shouldReport =
            currentChunk.length >= CHUNK_SIZE ||
            processedCount >= files.length ||
            now - lastReportTime > 200

          if (shouldReport) {
            const elapsedSec = Math.max(0.1, (now - startTime) / 1000)
            const tracksPerSec = Math.round(processedCount / elapsedSec)
            const remainingFiles = Math.max(0, files.length - processedCount)
            const etaSeconds = tracksPerSec > 0 ? Math.round(remainingFiles / tracksPerSec) : 0
            const lastPath = batch[batch.length - 1] || ''

            sendEvent('progress', {
              processedFiles: Math.min(processedCount, files.length),
              totalFiles: files.length,
              currentFileName: path.basename(lastPath),
              currentAlbumName: path.basename(path.dirname(lastPath)),
              tracksPerSecond: tracksPerSec,
              estimatedTimeRemainingSeconds: etaSeconds,
              discoveredReleases: discoveredAlbums.size,
              discoveredWorks: discoveredWorks.size,
            })

            if (currentChunk.length > 0) {
              sendEvent('chunk', { items: currentChunk })
              currentChunk = []
            }

            lastReportTime = now
          }
        }

        // Flush any remaining items in chunk buffer
        if (currentChunk.length > 0 && !isClosed) {
          sendEvent('chunk', { items: currentChunk })
          currentChunk = []
        }

        if (!isClosed) {
          sendEvent('complete', {
            totalDiscovered: files.length,
            totalParsed: processedCount,
            totalAlbums: discoveredAlbums.size,
            totalWorks: discoveredWorks.size,
            rootPath: normalized,
            diskStats,
          })
          res.end()
        }
      })

      // 1.5 Real-Time Audio Streaming with HTTP 206 Byte-Range Scrubbing
      server.middlewares.use('/api/track-stream', async (req, res) => {
        const url = new URL(req.url || '', `http://${req.headers.host}`)
        const targetPath = url.searchParams.get('path')

        if (!targetPath) {
          res.statusCode = 400
          res.end('Missing ?path= parameter')
          return
        }

        const cleanedPath = targetPath.trim().replace(/^["']+|["']+$/g, '')
        const normalized = path.resolve(cleanedPath)

        const uncMatch = cleanedPath.match(/^\\\\([^\\]+)/)
        if (uncMatch) {
          const host = uncMatch[1]
          const reachable = await isUncHostReachable(host)
          if (!reachable) {
            res.statusCode = 404
            res.end(`Network storage host "${host}" is currently unreachable.`)
            return
          }
        }

        if (!fs.existsSync(normalized) || !fs.statSync(normalized).isFile()) {
          res.statusCode = 404
          res.end(`Audio file not found: "${targetPath}"`)
          return
        }

        const stat = fs.statSync(normalized)
        const fileSize = stat.size
        const ext = path.extname(normalized).toLowerCase()

        const mimeTypes: Record<string, string> = {
          '.flac': 'audio/flac',
          '.wav': 'audio/wav',
          '.mp3': 'audio/mpeg',
          '.m4a': 'audio/mp4',
          '.aac': 'audio/aac',
          '.ogg': 'audio/ogg',
          '.opus': 'audio/opus',
          '.aiff': 'audio/aiff',
          '.aif': 'audio/aiff',
        }
        const contentType = mimeTypes[ext] || 'audio/octet-stream'

        const range = req.headers.range
        if (range) {
          const parts = range.replace(/bytes=/, '').split('-')
          const start = parseInt(parts[0], 10)
          const end = parts[1] ? parseInt(parts[1], 10) : fileSize - 1
          const chunksize = end - start + 1
          const file = fs.createReadStream(normalized, { start, end })

          res.writeHead(206, {
            'Content-Range': `bytes ${start}-${end}/${fileSize}`,
            'Accept-Ranges': 'bytes',
            'Content-Length': chunksize,
            'Content-Type': contentType,
          })
          file.pipe(res)
        } else {
          res.writeHead(200, {
            'Content-Length': fileSize,
            'Content-Type': contentType,
            'Accept-Ranges': 'bytes',
          })
          fs.createReadStream(normalized).pipe(res)
        }
      })

      // 2. On-Demand Track / Directory Artwork Extraction
      server.middlewares.use('/api/track-art', async (req, res) => {
        const url = new URL(req.url || '', `http://${req.headers.host}`)
        const targetPath = url.searchParams.get('path')

        if (!targetPath) {
          res.statusCode = 400
          res.end('Missing ?path= parameter')
          return
        }

        const cleanedPath = targetPath.trim().replace(/^["']+|["']+$/g, '')
        const normalized = path.resolve(cleanedPath)
        const isStrict = url.searchParams.get('strict') === 'true' || url.searchParams.get('fallback') === '404'

        const sendPlaceholderSvg = (titleHint?: string) => {
          const displayTitle = (titleHint || 'Archival Master')
            .replace(/&/g, '&amp;')
            .replace(/</g, '&lt;')
            .replace(/>/g, '&gt;')
          const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 400" width="100%" height="100%">
  <defs>
    <radialGradient id="discGrad" cx="50%" cy="50%" r="50%">
      <stop offset="0%" stop-color="#1E2433" />
      <stop offset="65%" stop-color="#0E121A" />
      <stop offset="100%" stop-color="#07090D" />
    </radialGradient>
    <linearGradient id="neonRim" x1="0%" y1="0%" x2="100%" y2="100%">
      <stop offset="0%" stop-color="#00F5FF" />
      <stop offset="100%" stop-color="#ADFF2F" />
    </linearGradient>
  </defs>
  <rect width="400" height="400" fill="#0A0C10" rx="12"/>
  <circle cx="200" cy="200" r="160" fill="url(#discGrad)" stroke="#1F293D" stroke-width="2"/>
  <circle cx="200" cy="200" r="135" fill="none" stroke="#161B26" stroke-width="1"/>
  <circle cx="200" cy="200" r="110" fill="none" stroke="#222A3B" stroke-width="0.8"/>
  <circle cx="200" cy="200" r="85" fill="none" stroke="#161B26" stroke-width="1"/>
  <circle cx="200" cy="200" r="55" fill="#121622" stroke="url(#neonRim)" stroke-width="2"/>
  <circle cx="200" cy="200" r="10" fill="#00F5FF" fill-opacity="0.9"/>
  <circle cx="200" cy="200" r="3" fill="#0A0C10"/>
  <text x="200" y="325" font-family="-apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif" font-size="11" font-weight="700" fill="#00F5FF" text-anchor="middle" letter-spacing="2.5">CADENCE ARCHIVAL</text>
  <text x="200" y="345" font-family="-apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif" font-size="9" font-weight="500" fill="#64748B" text-anchor="middle" letter-spacing="1">BIT-PERFECT MASTER</text>
  <text x="200" y="365" font-family="-apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif" font-size="10" font-weight="600" fill="#94A3B8" text-anchor="middle">${displayTitle.slice(0, 32)}</text>
</svg>`.trim()

          res.setHeader('Content-Type', 'image/svg+xml; charset=utf-8')
          res.setHeader('Cache-Control', 'public, max-age=3600')
          res.statusCode = 200
          res.end(svg)
        }

        const uncMatch = cleanedPath.match(/^\\\\([^\\]+)/)
        if (uncMatch) {
          const host = uncMatch[1]
          const reachable = await isUncHostReachable(host)
          if (!reachable) {
            if (isStrict) {
              res.statusCode = 404
              res.end(`Host "${host}" is currently unreachable`)
              return
            }
            sendPlaceholderSvg(path.basename(cleanedPath))
            return
          }
        }

        if (!fs.existsSync(normalized)) {
          if (isStrict) {
            res.statusCode = 404
            res.end('File or directory not found')
            return
          }
          sendPlaceholderSvg(path.basename(cleanedPath))
          return
        }

        try {
          const stat = fs.statSync(normalized)
          const isDir = stat.isDirectory()
          const dir = isDir ? normalized : path.dirname(normalized)

          // 1. If an image file was directly specified
          if (!isDir && /\.(jpe?g|png|webp|svg)$/i.test(normalized)) {
            const ext = path.extname(normalized).toLowerCase()
            const mime = ext === '.png' ? 'image/png' : ext === '.webp' ? 'image/webp' : ext === '.svg' ? 'image/svg+xml' : 'image/jpeg'
            res.setHeader('Content-Type', mime)
            res.setHeader('Cache-Control', 'public, max-age=86400')
            res.end(fs.readFileSync(normalized))
            return
          }

          // 2. Check for image files in the directory with smart prioritized matching
          try {
            const files = fs.readdirSync(dir)
            const imgFiles = files.filter((f) => /\.(jpe?g|png|webp)$/i.test(f))

            if (imgFiles.length > 0) {
              // Priority 1: Front cover scan (e.g. "Dil Se - 00 - Front Cover.jpg", "front.jpg", "Front.jpeg", "Cover - Front.jpg")
              let chosenArt = imgFiles.find((f) => /front\s*cover|front/i.test(f))

              // Priority 2: Standard cover or folder art (e.g. "Folder.jpg", "cover.png", "Cover.jpg", "album.jpg")
              if (!chosenArt) {
                chosenArt = imgFiles.find((f) => /^(cover|folder|album)/i.test(f) || /cover|folder|album/i.test(f))
              }

              // Priority 3: Booklet, scan, artwork, or disc image
              if (!chosenArt) {
                chosenArt = imgFiles.find((f) => /art|artwork|scan|booklet|cd|disc/i.test(f))
              }

              // Priority 4: Any first image file in the directory
              if (!chosenArt) {
                chosenArt = imgFiles[0]
              }

              if (chosenArt) {
                const dynPath = path.join(dir, chosenArt)
                const ext = path.extname(dynPath).toLowerCase()
                const mime = ext === '.png' ? 'image/png' : ext === '.webp' ? 'image/webp' : 'image/jpeg'
                res.setHeader('Content-Type', mime)
                res.setHeader('Cache-Control', 'public, max-age=86400')
                res.end(fs.readFileSync(dynPath))
                return
              }
            }
          } catch {}

          // Also check parent directory if current folder is a disc subfolder (e.g. CD 1, Disc 2)
          const parentDir = path.dirname(dir)
          if (/^(cd\s*\d+|disc\s*\d+|disk\s*\d+|side\s*[a-d]|\d+)$/i.test(path.basename(dir))) {
            try {
              const pFiles = fs.readdirSync(parentDir)
              const pImgFiles = pFiles.filter((f) => /\.(jpe?g|png|webp)$/i.test(f))
              const pChosen =
                pImgFiles.find((f) => /front\s*cover|front/i.test(f)) ||
                pImgFiles.find((f) => /cover|folder|album/i.test(f)) ||
                pImgFiles[0]
              if (pChosen) {
                const candPath = path.join(parentDir, pChosen)
                const ext = path.extname(candPath).toLowerCase()
                const mime = ext === '.png' ? 'image/png' : ext === '.webp' ? 'image/webp' : 'image/jpeg'
                res.setHeader('Content-Type', mime)
                res.setHeader('Cache-Control', 'public, max-age=86400')
                res.end(fs.readFileSync(candPath))
                return
              }
            } catch {}
          }

          // 3. Check if cadence-album.sidecar.json has a coverArtUrl (e.g. iTunes or MusicBrainz URL)
          try {
            const albSidecar = path.join(dir, 'cadence-album.sidecar.json')
            if (fs.existsSync(albSidecar)) {
              const albData = JSON.parse(fs.readFileSync(albSidecar, 'utf8'))
              const remoteArt = albData.coverArtUrl || albData.artworkUrl
              if (remoteArt && typeof remoteArt === 'string' && remoteArt.startsWith('http')) {
                res.writeHead(302, { Location: remoteArt })
                res.end()
                return
              }
            }
          } catch {}

          // 4. Extract embedded picture via music-metadata
          const { parseFile } = await import('music-metadata')
          let audioFilePath = !isDir ? normalized : null

          // If directory, find first audio file in it
          if (isDir) {
            try {
              const dirFiles = fs.readdirSync(dir)
              const audioFile = dirFiles.find((f) =>
                /\.(flac|m4a|alac|mp3|wav|ogg|aiff|ape|wv|dsf|dff)$/i.test(f)
              )
              if (audioFile) audioFilePath = path.join(dir, audioFile)
            } catch {}
          }

          if (audioFilePath && fs.existsSync(audioFilePath)) {
            try {
              const meta = await parseFile(audioFilePath)
              if (meta.common.picture && meta.common.picture.length > 0) {
                const pic = meta.common.picture[0]
                res.setHeader('Content-Type', pic.format || 'image/jpeg')
                res.setHeader('Cache-Control', 'public, max-age=86400')
                res.end(pic.data)
                return
              }
            } catch {}
          }

          if (isStrict) {
            res.statusCode = 404
            res.end('No cover artwork found')
            return
          }

          // Generate dark audiophile SVG placeholder with album title hint
          let titleHint = path.basename(dir).replace(/\s*cd\s*rip/gi, '').trim()
          try {
            const albSidecar = path.join(dir, 'cadence-album.sidecar.json')
            if (fs.existsSync(albSidecar)) {
              const albData = JSON.parse(fs.readFileSync(albSidecar, 'utf8'))
              if (albData.album) titleHint = albData.album
            }
          } catch {}

          sendPlaceholderSvg(titleHint)
        } catch (err: any) {
          if (isStrict) {
            res.statusCode = 500
            res.end(`Failed to extract artwork: ${err.message}`)
            return
          }
          sendPlaceholderSvg(path.basename(cleanedPath))
        }
      })

      // 3. Fallback Batch Scan Endpoint (high-capacity up to 50,000 files)
      server.middlewares.use('/api/scan-local-dir', async (req, res) => {
        const url = new URL(req.url || '', `http://${req.headers.host}`)
        const targetPath = url.searchParams.get('path')

        res.setHeader('Content-Type', 'application/json')

        if (!targetPath) {
          res.statusCode = 400
          res.end(JSON.stringify({ error: 'Missing ?path= parameter' }))
          return
        }

        const normalized = path.resolve(targetPath)
        if (!fs.existsSync(normalized)) {
          res.statusCode = 404
          res.end(JSON.stringify({ error: `Directory not found on local disk: "${targetPath}"` }))
          return
        }

        try {
          const files = findAudioFilesRecursive(normalized, 50000)
          const diskStats = getDiskStats(normalized)
          const { parseFile } = await import('music-metadata')

          const parsedItems = []
          for (const filePath of files) {
            try {
              const stat = fs.statSync(filePath)
              const meta = await parseFile(filePath, { skipCovers: true })
              const common = meta.common || {}
              const format = meta.format || {}

              // Check for cadence-album.sidecar.json
              const albSidecar = path.join(path.dirname(filePath), 'cadence-album.sidecar.json')
              let albData: any = null
              if (fs.existsSync(albSidecar)) {
                try {
                  albData = JSON.parse(fs.readFileSync(albSidecar, 'utf8'))
                } catch {}
              }

              // Check if .sidecar.json exists next to this audio file
              let sidecarData: any = null
              const sidecarPath = `${filePath}.sidecar.json`
              if (fs.existsSync(sidecarPath)) {
                try {
                  const raw = fs.readFileSync(sidecarPath, 'utf8')
                  sidecarData = JSON.parse(raw)
                } catch {}
              }
              const sMeta = sidecarData?.metadata || {}

              const dir1 = path.basename(path.dirname(filePath))
              const dir2 = path.basename(path.dirname(path.dirname(filePath)))
              let folderName = sMeta.folderName || albData?.folderName || dir1
              let folderPath = path.dirname(filePath)

              if (/^(cd\s*\d+|disc\s*\d+|disk\s*\d+|side\s*[a-d]|\d+)$/i.test(dir1)) {
                if (dir2 && !['oriental', 'master', 'music'].includes(dir2.toLowerCase())) {
                  folderName = dir2
                  folderPath = path.dirname(path.dirname(filePath))
                }
              }

              // Path-based language detection
              const normalizedPath = filePath.replace(/\\/g, '/')
              let pathLanguage = ''
              if (/\/(hindi|bollywood)\//i.test(normalizedPath)) pathLanguage = 'Hindi'
              else if (/\/(tamil|kollywood)\//i.test(normalizedPath)) pathLanguage = 'Tamil'
              else if (/\/(telugu|tollywood)\//i.test(normalizedPath)) pathLanguage = 'Telugu'
              else if (/\/(malayalam|mollywood)\//i.test(normalizedPath)) pathLanguage = 'Malayalam'
              else if (/\/(kannada|sandalwood)\//i.test(normalizedPath)) pathLanguage = 'Kannada'

              let albumName = sMeta.album || albData?.album || common.album
              const isGenericCompilation = Boolean(
                albumName &&
                /^(signature collection|greatest hits|best of|the best of|collection|the very best|definitive|box\s*set|boxset|anthology|compilation|various artists)/i.test(albumName.trim())
              )
              const isFolderClean = Boolean(
                folderName &&
                !['music', 'audio', 'master', 'songs', 'flac', 'wav', 'mp3', 'cd rip'].includes(folderName.toLowerCase()) &&
                !/^(cd\s*\d+|disc\s*\d+|\d+)$/i.test(folderName)
              )

              if (!albumName || (isGenericCompilation && isFolderClean)) {
                albumName = folderName
              }

              const finalFolderName = folderName
              const finalFolderPath = folderPath
              const finalTitle = sMeta.title || common.title || path.basename(filePath).replace(/\.[^/.]+$/, '').replace(/^\d+[\s._-]+/, '')
              const finalArtist = sMeta.artist || common.artist || common.albumartist || (dir2 && !['master', 'music', 'hindi', 'tamil', 'telugu'].includes(dir2.toLowerCase()) ? dir2 : 'Unknown Artist')
              const finalAlbum = albumName || folderName
              const finalComposer = sMeta.composer || common.composer || (dir2 && !['master', 'music', 'hindi', 'tamil', 'telugu'].includes(dir2.toLowerCase()) ? dir2 : '')
              const finalYear = sMeta.year || common.year || (common.originalyear as number) || undefined
              const finalTrackNo = sMeta.trackNumber !== undefined ? sMeta.trackNumber : (common.track || { no: undefined, of: undefined })
              const finalGenre = normalizeGenreTags(sMeta?.genre ?? common.genre)

              parsedItems.push({
                fileName: path.basename(filePath),
                filePath,
                folderName: finalFolderName,
                folderPath: finalFolderPath,
                fileSize: stat.size,
                lastModified: stat.mtimeMs,
                sidecarStatus: sidecarData ? 'committed' : 'none',
                common: {
                  title: finalTitle,
                  artist: finalArtist,
                  album: finalAlbum,
                  composer: finalComposer,
                  year: finalYear,
                  track: typeof finalTrackNo === 'number' ? { no: finalTrackNo, of: common.track?.of } : finalTrackNo,
                  disk: common.disk || { no: 1, of: 1 },
                  genre: finalGenre,
                  work: (common as any).work,
                  movement: (common as any).movement,
                  opus: (common as any).opus,
                  dynamic_range: (common as any).dynamic_range,
                  replaygain_track_gain: common.replaygain_track_gain,
                  replaygain_track_peak: common.replaygain_track_peak,
                  language: sMeta.language || pathLanguage || common.language || (common as any).language || '',
                },
                native: meta.native || {},
                format: {
                  container: format.container || path.extname(filePath).slice(1).toUpperCase(),
                  sampleRate: format.sampleRate || 44100,
                  bitsPerSample: format.bitsPerSample || 16,
                  duration: format.duration || 180,
                  lossless: format.lossless ?? true,
                },
              })
            } catch (err) {
              console.warn(`Could not parse audio file: ${filePath}`, err)
              try {
                const stat = fs.statSync(filePath)
                const dir1 = path.basename(path.dirname(filePath))
                const albSidecar = path.join(path.dirname(filePath), 'cadence-album.sidecar.json')
                let albData: any = null
                if (fs.existsSync(albSidecar)) {
                  try {
                    albData = JSON.parse(fs.readFileSync(albSidecar, 'utf8'))
                  } catch {}
                }
                let sMeta: any = null
                const trkSidecar = `${filePath}.sidecar.json`
                if (fs.existsSync(trkSidecar)) {
                  try {
                    sMeta = JSON.parse(fs.readFileSync(trkSidecar, 'utf8'))?.metadata || null
                  } catch {}
                }
                const finalTitle = sMeta?.title || path.basename(filePath).replace(/\.[^/.]+$/, '')
                const finalArtist = sMeta?.artist || 'Unknown Artist'
                const finalAlbum = sMeta?.album || albData?.album || dir1
                parsedItems.push({
                  fileName: path.basename(filePath),
                  filePath,
                  folderName: sMeta?.folderName || albData?.folderName || dir1,
                  folderPath: path.dirname(filePath),
                  fileSize: stat.size,
                  lastModified: stat.mtimeMs,
                  sidecarStatus: sMeta ? 'committed' : 'none',
                  common: {
                    title: finalTitle,
                    artist: finalArtist,
                    album: finalAlbum,
                    composer: sMeta?.composer || '',
                    year: sMeta?.year,
                    track: sMeta?.trackNumber ? { no: sMeta.trackNumber } : undefined,
                    genre: normalizeGenreTags(sMeta?.genre),
                  },
                  format: {
                    container: path.extname(filePath).slice(1).toUpperCase(),
                    sampleRate: 44100,
                    bitsPerSample: 16,
                    duration: 180,
                    lossless: true,
                  },
                })
              } catch {}
            }
          }

          res.statusCode = 200
          res.end(
            JSON.stringify({
              success: true,
              directory: normalized,
              diskStats,
              totalDiscovered: files.length,
              totalParsed: parsedItems.length,
              items: parsedItems,
            })
          )
        } catch (error: any) {
          res.statusCode = 500
          res.end(JSON.stringify({ error: error?.message || 'Failed to scan directory' }))
        }
      })

      // 4. Apple iTunes Search API with Multi-Tier Resilient Fuzzy Fallback
      server.middlewares.use('/api/itunes-search', async (req, res) => {
        const url = new URL(req.url || '', `http://${req.headers.host}`)
        const limit = Number(url.searchParams.get('maxRequests'))
        const refresh = url.searchParams.get('refresh') === '1'
        const controller = new AbortController()
        res.once('close', () => controller.abort())
        const appleFetch = (endpoint: string, timeoutMs: number) => {
          controller.signal.throwIfAborted()
          return refresh
            ? fetchAppleWithQuota(endpoint, controller.signal, timeoutMs)
            : fetch(endpoint, {
              signal: AbortSignal.any([controller.signal, AbortSignal.timeout(timeoutMs)]),
              redirect: limit > 0 ? 'error' : 'follow',
            })
        }
        const artist = url.searchParams.get('artist') || ''
        const composer = url.searchParams.get('composer') || ''
        const title = url.searchParams.get('title') || ''
        const album = url.searchParams.get('album') || ''
        const entity = url.searchParams.get('entity') || (title ? 'song' : 'album')

        res.setHeader('Content-Type', 'application/json')
        res.setHeader('Access-Control-Allow-Origin', '*')

        const releaseId = refresh ? url.searchParams.get('releaseId') : null
        if (releaseId && /^\d+$/.test(releaseId)) {
          try {
            const lookup = await appleFetch(`https://itunes.apple.com/lookup?id=${releaseId}&country=in&entity=song`, 6000)
            if (lookup.ok) {
              const evidence = await lookup.json()
              if (!controller.signal.aborted) res.end(JSON.stringify(evidence))
              return
            }
          } catch {}
          if (!controller.signal.aborted) {
            res.statusCode = 502
            res.end(JSON.stringify({ message: 'The Apple release lookup did not complete.' }))
          }
          return
        }

        const cleanTerm = (s: string) =>
          s
            .replace(/\.(mp3|flac|wav|m4a|aac|alac|dsf|dff|ogg|aiff?|wma)$/i, '')
            .replace(/^\d+[\s._-]+/, '')
            .replace(/\(.*?\)/g, ' ')
            .replace(/\[.*?\]/g, ' ')
            .replace(/cd\s*rip/gi, ' ')
            .replace(/flac|alac|wav|mp3|dsd|dsf|hi-res|remaster(ed)?/gi, ' ')
            .replace(/[\s_-]+/g, ' ')
            .trim()

        let cleanArtist = cleanTerm(artist)
        let cleanComposer = cleanTerm(composer)
        let cleanTitle = cleanTerm(title)
        let cleanAlbum = cleanTerm(album)

        if (/^(unknown|unknown\s*artist|various|various\s*artists|untitled|untagged|cd\s*rip)$/i.test(cleanArtist)) {
          cleanArtist = ''
        }
        if (/^(unknown|unknown\s*composer|various|various\s*composers|untitled|untagged)$/i.test(cleanComposer)) {
          cleanComposer = ''
        }

        // Canonical alias expansion for authoritative composers/artists (e.g., Illayaraja -> Ilaiyaraaja)
        if (/^ill?ayara[aj]+a?h?$/i.test(cleanArtist)) {
          cleanArtist = 'Ilaiyaraaja'
        }
        if (/^ill?ayara[aj]+a?h?$/i.test(cleanComposer)) {
          cleanComposer = 'Ilaiyaraaja'
        }

        // Generate transliteration variants for album titles (e.g. Aanand -> Anand, Paasa Mazhai -> Pasa Mazhai)
        const albumVariants: string[] = []
        if (cleanAlbum) {
          albumVariants.push(cleanAlbum)
          const comp = cleanAlbum.replace(/([aeiou])\1+/gi, '$1')
          if (comp && !albumVariants.includes(comp)) albumVariants.push(comp)
        }

        let foundItem: any = null

        // Primary entity search if entity === 'album' or no song title provided
        if (entity === 'album' || !cleanTitle) {
          const albumQueries: string[] = []
          for (const alb of albumVariants) {
            if (cleanComposer) albumQueries.push(`${alb} ${cleanComposer}`.trim())
            if (cleanArtist && cleanArtist !== cleanComposer) albumQueries.push(`${alb} ${cleanArtist}`.trim())
          }
          for (const alb of albumVariants) {
            albumQueries.push(alb)
          }

          // Reserve the track lookup independently of the number of search queries.
          const searchLimit = limit > 0 ? Math.max(1, Math.min(6, limit) - 1) : albumQueries.length
          for (const q of [...new Set(albumQueries)].slice(0, searchLimit)) {
            if (controller.signal.aborted) return
            try {
              const itunesUrl = `https://itunes.apple.com/search?term=${encodeURIComponent(q)}&country=in&entity=album&limit=8`
              const itunesRes = await appleFetch(itunesUrl, 6000)
              if (refresh && !itunesRes.ok) {
                res.statusCode = 502
                res.end(JSON.stringify({ success: false, message: 'Apple album search failed.' }))
                return
              }
              if (itunesRes.ok) {
                const data = (await itunesRes.json()) as any
                if (data.results && data.results.length > 0) {
                  const isRegional = (n: string) => /\[(?:tamil|telugu|kannada|malayalam)\s+version\]|\((?:tamil|telugu|kannada|malayalam)\s+version\)/i.test(n)
                  const phoneticStem = (str: string) =>
                    str
                      .toLowerCase()
                      .replace(/y/g, 'i')
                      .replace(/w/g, 'v')
                      .replace(/[uae]/g, 'o')
                      .replace(/([a-z])\1+/g, '$1')
                      .replace(/[^a-z0-9]+/g, '')
                  const albumMatches = (candName: string, targetAlbum: string) => {
                    if (!candName || !targetAlbum) return false
                    const c = candName.toLowerCase()
                    const t = targetAlbum.toLowerCase()
                    if (c.includes(t) || t.includes(c)) return true
                    const stemC = phoneticStem(c)
                    const stemT = phoneticStem(t)
                    return Boolean(stemC && stemT && (stemC.includes(stemT) || stemT.includes(stemC)))
                  }
                  const matched =
                    data.results.find((r: any) => {
                      const name = (r.collectionName || '').toLowerCase()
                      return albumMatches(name, cleanAlbum) && !/-\s*single\b/i.test(name) && !isRegional(name)
                    }) ||
                    data.results.find((r: any) => {
                      const name = (r.collectionName || '').toLowerCase()
                      return albumMatches(name, cleanAlbum) && !/-\s*single\b/i.test(name)
                    }) ||
                    data.results.find((r: any) => albumMatches((r.collectionName || '').toLowerCase(), cleanAlbum))
                  if (matched) {
                    foundItem = {
                      artistName: matched.artistName,
                      trackName: matched.collectionName,
                      collectionName: matched.collectionName,
                      releaseDate: matched.releaseDate,
                      primaryGenreName: matched.primaryGenreName,
                      artworkUrl100: matched.artworkUrl100,
                      copyright: matched.copyright,
                      collectionId: matched.collectionId,
                    }
                    break
                  }
                }
              }
            } catch {
              if (controller.signal.aborted) return
              if (refresh) {
                res.statusCode = 502
                res.end(JSON.stringify({ success: false, message: 'Apple album search did not complete.' }))
                return
              }
            }
          }
        }

        // Song entity queries if not found yet
        if (!foundItem && !limit) {
          const searchQueries = [
            cleanComposer && cleanTitle ? `${cleanComposer} ${cleanTitle}`.trim() : null,
            cleanArtist && cleanTitle ? `${cleanArtist} ${cleanTitle}`.trim() : null,
            cleanComposer && cleanAlbum ? `${cleanComposer} ${cleanAlbum}`.trim() : null,
            cleanArtist && cleanAlbum ? `${cleanArtist} ${cleanAlbum}`.trim() : null,
            cleanTitle ? `${cleanTitle}`.trim() : null,
            cleanAlbum ? `${cleanAlbum}`.trim() : null,
          ].filter(Boolean) as string[]

          for (const q of searchQueries) {
            try {
              const itunesUrl = `https://itunes.apple.com/search?term=${encodeURIComponent(q)}&entity=song&limit=5`
              const itunesRes = await appleFetch(itunesUrl, 6000)
              if (itunesRes.ok) {
                const data = (await itunesRes.json()) as any
                if (data.results && data.results.length > 0) {
                  foundItem = data.results[0]
                  break
                }
              }
            } catch {}
          }
        }

        // Secondary fallback: query album entity with artist validation guard
        if (!foundItem && cleanAlbum && !limit) {
          try {
            for (const albName of albumVariants) {
              const itunesUrl = `https://itunes.apple.com/search?term=${encodeURIComponent(albName)}&entity=album&limit=5`
              const itunesRes = await appleFetch(itunesUrl, 6000)
              if (itunesRes.ok) {
                const data = (await itunesRes.json()) as any
                if (data.results && data.results.length > 0) {
                  // If artist or composer was specified, require correlation to avoid random single hits (e.g. Christ Media)
                  const targetArtist = (cleanComposer || cleanArtist || '').toLowerCase().replace(/[^a-z0-9]/g, '')
                  const matched = targetArtist
                    ? data.results.find((r: any) => {
                        const candArt = (r.artistName || '').toLowerCase().replace(/[^a-z0-9]/g, '')
                        return candArt.includes(targetArtist) || targetArtist.includes(candArt)
                      })
                    : data.results[0]

                  if (matched) {
                    foundItem = {
                      artistName: matched.artistName,
                      trackName: cleanTitle || matched.collectionName,
                      collectionName: matched.collectionName,
                      releaseDate: matched.releaseDate,
                      primaryGenreName: matched.primaryGenreName,
                      artworkUrl100: matched.artworkUrl100,
                      copyright: matched.copyright,
                      collectionId: matched.collectionId,
                    }
                    break
                  }
                }
              }
            }
          } catch {}
        }

        if (controller.signal.aborted) return
        if (!foundItem) {
          res.statusCode = 404
          res.end(JSON.stringify({ success: false, message: 'No iTunes match found' }))
          return
        }

        let providerTracks: any[] = []
        if (foundItem.collectionId) {
          try {
            const lookupUrl = `https://itunes.apple.com/lookup?id=${foundItem.collectionId}&country=in&entity=song`
            const lookupRes = await appleFetch(lookupUrl, 4000)
            if (lookupRes.ok) {
              const lookupData = (await lookupRes.json()) as any
              if (lookupData.results && lookupData.results.length > 1) {
                providerTracks = lookupData.results
                  .filter((item: any) => item.wrapperType === 'track')
                  .map((t: any) => ({
                    trackId: t.trackId == null ? undefined : String(t.trackId),
                    trackNumber: t.trackNumber,
                    trackName: t.trackName,
                    artistName: t.artistName,
                  }))
              }
            }
          } catch {}
        }
        if (controller.signal.aborted) return
        if (refresh && providerTracks.length === 0) {
          res.statusCode = 502
          res.end(JSON.stringify({ success: false, message: 'Apple matched the release, but the track lookup did not return songs.' }))
          return
        }

        const highResArt = foundItem.artworkUrl100
          ? foundItem.artworkUrl100.replace('100x100bb.jpg', '3000x3000bb.jpg')
          : ''

        res.statusCode = 200
        res.end(
          JSON.stringify({
            success: true,
            provider: 'itunes',
            releaseId: String(foundItem.collectionId || foundItem.trackId || ''),
            confidenceScore: 0.95,
            releaseTitle: foundItem.collectionName || cleanAlbum,
            artistCredit: foundItem.artistName || cleanArtist,
            composer: foundItem.artistName || cleanArtist,
            trackTitle: foundItem.trackName || cleanTitle,
            releaseYear: foundItem.releaseDate ? new Date(foundItem.releaseDate).getFullYear() : undefined,
            genre: foundItem.primaryGenreName || 'Soundtrack',
            label: foundItem.copyright || 'Apple Music Catalog',
            catalogNumber: `ITUNES-${foundItem.collectionId || foundItem.trackId || 'MSTR'}`,
            barcodeUpc: '',
            coverArtUrl: highResArt,
            coverResolution: '3000x3000px (Apple Music Master Scan)',
            tracks: providerTracks,
          })
        )
      })

      // 5. MusicBrainz Search API with 1-Req/Sec Rate Limiter & Multi-Tier Fuzzy Fallback
      let lastMbTime = 0
      const mbFetch = async (endpoint: string, signal: AbortSignal, bounded: boolean) => {
        const now = Date.now()
        const wait = Math.max(0, 1100 - (now - lastMbTime))
        if (wait > 0) await delay(wait, undefined, { signal })
        signal.throwIfAborted()
        lastMbTime = Date.now()
        return fetch(endpoint, {
          headers: {
            'User-Agent': 'CadenceMusicAgent/1.0.0 (https://github.com/cadence-audio)',
            Accept: 'application/json',
          },
          redirect: bounded ? 'error' : 'follow',
          signal: AbortSignal.any([signal, AbortSignal.timeout(7000)]),
        })
      }

      // 4b. Multi-Tier Artist Portrait Search (Apple Music OG -> Deezer -> MusicBrainz/Wikidata)
      server.middlewares.use('/api/artist-portrait-search', async (req, res) => {
        const url = new URL(req.url || '', `http://${req.headers.host}`)
        const artist = url.searchParams.get('artist') || url.searchParams.get('name') || ''

        res.setHeader('Content-Type', 'application/json')
        res.setHeader('Access-Control-Allow-Origin', '*')

        if (!artist.trim()) {
          res.end(JSON.stringify({ success: false, candidates: [] }))
          return
        }

        const cleanArtist = artist.trim()
        const candidates: {
          provider: 'apple' | 'deezer' | 'wikimedia'
          providerLabel: string
          portraitUrl: string
          width: number
          height: number
        }[] = []

        // Tier 1: Apple Music OpenGraph Scraper
        try {
          const itunesUrl = `https://itunes.apple.com/search?term=${encodeURIComponent(cleanArtist)}&entity=musicArtist&limit=1`
          const itunesRes = await fetch(itunesUrl, { signal: AbortSignal.timeout(5000) })
          if (itunesRes.ok) {
            const data = (await itunesRes.json()) as any
            const artistItem = data.results?.[0]
            const viewUrl = artistItem?.artistLinkUrl || artistItem?.artistViewUrl
            if (viewUrl) {
              const htmlRes = await fetch(viewUrl, {
                headers: {
                  'User-Agent':
                    'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36',
                },
                signal: AbortSignal.timeout(5000),
              })
              if (htmlRes.ok) {
                const html = await htmlRes.text()
                const match = html.match(/<meta\s+(?:property|name)=["']og:image["']\s+content=["']([^"']+)["']/i)
                  || html.match(/<meta\s+content=["']([^"']+)["']\s+(?:property|name)=["']og:image["']/i)
                if (match && match[1]) {
                  const ogUrl = match[1]
                  const hiResUrl = ogUrl
                    .replace(/\/\d+x\d+[a-zA-Z]*\.(jpg|png|webp)/i, '/1000x1000bb.jpg')
                    .replace(/\/\d+x\d+cw\.(jpg|png|webp)/i, '/1000x1000bb.jpg')
                  candidates.push({
                    provider: 'apple',
                    providerLabel: 'Apple Music Editorial (1000×1000)',
                    portraitUrl: hiResUrl,
                    width: 1000,
                    height: 1000,
                  })
                }
              }
            }
          }
        } catch {}

        // Tier 2: Deezer Public Artist API (Zero-Auth, Instant JSON)
        try {
          const deezerUrl = `https://api.deezer.com/search/artist?q=${encodeURIComponent(cleanArtist)}&limit=1`
          const deezerRes = await fetch(deezerUrl, { signal: AbortSignal.timeout(5000) })
          if (deezerRes.ok) {
            const data = (await deezerRes.json()) as any
            const first = data.data?.[0]
            if (first && first.picture_xl && !first.picture_xl.includes('default_artist')) {
              candidates.push({
                provider: 'deezer',
                providerLabel: 'Deezer Studio Headshot (1000×1000)',
                portraitUrl: first.picture_xl,
                width: 1000,
                height: 1000,
              })
            }
          }
        } catch {}

        // Tier 3: MusicBrainz -> Wikidata -> Wikimedia Commons
        try {
          const mbUrl = `https://musicbrainz.org/ws/2/artist/?query=artist:${encodeURIComponent(cleanArtist)}&fmt=json&limit=1`
          const mbRes = await fetch(mbUrl, {
            headers: {
              'User-Agent': 'CadenceMusicAgent/1.0.0 (https://github.com/cadence-audio)',
              Accept: 'application/json',
            },
            signal: AbortSignal.timeout(5000),
          })
          if (mbRes.ok) {
            const mbData = (await mbRes.json()) as any
            const artistItem = mbData.artists?.[0]
            if (artistItem?.id) {
              const relUrl = `https://musicbrainz.org/ws/2/artist/${artistItem.id}?inc=url-rels&fmt=json`
              const relRes = await fetch(relUrl, {
                headers: {
                  'User-Agent': 'CadenceMusicAgent/1.0.0 (https://github.com/cadence-audio)',
                  Accept: 'application/json',
                },
                signal: AbortSignal.timeout(5000),
              })
              if (relRes.ok) {
                const relData = (await relRes.json()) as any
                const wikidataRel = relData.relations?.find(
                  (r: any) => r.type === 'wikidata' || r.url?.resource?.includes('wikidata.org/wiki/')
                )
                if (wikidataRel?.url?.resource) {
                  const qidMatch = wikidataRel.url.resource.match(/Q\d+/)
                  if (qidMatch) {
                    const qid = qidMatch[0]
                    const wdUrl = `https://www.wikidata.org/w/api.php?action=wbgetclaims&entity=${qid}&property=P18&format=json`
                    const wdRes = await fetch(wdUrl, { signal: AbortSignal.timeout(5000) })
                    if (wdRes.ok) {
                      const wdData = (await wdRes.json()) as any
                      const claim = wdData.claims?.P18?.[0]
                      const filename = claim?.mainsnak?.datavalue?.value
                      if (filename) {
                        const commonsUrl = `https://commons.wikimedia.org/wiki/Special:FilePath/${encodeURIComponent(filename)}?width=1000`
                        candidates.push({
                          provider: 'wikimedia',
                          providerLabel: 'Wikimedia Commons Archive',
                          portraitUrl: commonsUrl,
                          width: 1000,
                          height: 1000,
                        })
                      }
                    }
                  }
                }
              }
            }
          }
        } catch {}

        res.end(
          JSON.stringify({
            success: candidates.length > 0,
            artist: cleanArtist,
            candidates,
          })
        )
      })

      server.middlewares.use('/api/musicbrainz-search', async (req, res) => {
        const url = new URL(req.url || '', `http://${req.headers.host}`)
        const limit = Number(url.searchParams.get('maxRequests'))
        const controller = new AbortController()
        res.once('close', () => controller.abort())
        let remaining = limit > 0 ? Math.min(6, limit) : Infinity
        const releaseFetch = (endpoint: string) => {
          if (remaining < 1 || res.destroyed) return Promise.resolve(new Response(null, { status: 429 }))
          remaining--
          return mbFetch(endpoint, controller.signal, limit > 0)
        }
        const artist = url.searchParams.get('artist') || ''
        const composer = url.searchParams.get('composer') || ''
        const title = url.searchParams.get('title') || ''
        const album = url.searchParams.get('album') || ''
        const trackNum = parseInt(url.searchParams.get('trackNum') || url.searchParams.get('trackNumber') || '0', 10)

        res.setHeader('Content-Type', 'application/json')
        res.setHeader('Access-Control-Allow-Origin', '*')

        const cleanTerm = (s: string) =>
          s
            .replace(/\.(mp3|flac|wav|m4a|aac|alac|dsf|dff|ogg|aiff?|wma)$/i, '')
            .replace(/^\d+[\s._-]+/, '')
            .replace(/\(.*?\)/g, ' ')
            .replace(/\[.*?\]/g, ' ')
            .replace(/cd\s*rip/gi, ' ')
            .replace(/[\s_-]+/g, ' ')
            .trim()

        let cleanArtist = cleanTerm(artist)
        let cleanComposer = cleanTerm(composer)
        let cleanTitle = cleanTerm(title)
        let cleanAlbum = cleanTerm(album)

        if (/^(unknown|unknown\s*artist|various|various\s*artists)$/i.test(cleanArtist)) {
          cleanArtist = ''
        }

        // Canonical alias expansion for authoritative composers/artists (e.g., Illayaraja -> Ilaiyaraaja)
        if (/^ill?ayara[aj]+a?h?$/i.test(cleanArtist)) {
          cleanArtist = 'Ilaiyaraaja'
        }
        if (/^ill?ayara[aj]+a?h?$/i.test(cleanComposer)) {
          cleanComposer = 'Ilaiyaraaja'
        }

        const phoneticStem = (str: string) =>
          str
            .toLowerCase()
            .replace(/y/g, 'i')
            .replace(/w/g, 'v')
            .replace(/[uae]/g, 'o')
            .replace(/([a-z])\1+/g, '$1')
            .replace(/[^a-z0-9]+/g, '')

        const albumMatches = (candName: string, targetAlbum: string) => {
          if (!candName || !targetAlbum) return false
          const c = candName.toLowerCase()
          const t = targetAlbum.toLowerCase()
          if (c.includes(t) || t.includes(c)) return true
          const stemC = phoneticStem(c)
          const stemT = phoneticStem(t)
          return Boolean(stemC && stemT && (stemC.includes(stemT) || stemT.includes(stemC)))
        }

        try {
          // --- Tier 1: Release-First Lookup (Gets authentic album tracklist & Cover Art Archive) ---
          if (cleanAlbum && !/^(music|audio|songs|flac|wav|mp3|master|local)$/i.test(cleanAlbum)) {
            const targetArtist = cleanComposer || cleanArtist
            const artistClause = targetArtist
              ? ` AND (artist:"${targetArtist}" OR creditname:"${targetArtist}" OR artist:${targetArtist.split(/\s+/)[0]})`
              : ''
            const fuzzyWords = cleanAlbum
              .split(/\s+/)
              .map((w) => (w.length >= 4 ? `${w}~1` : w))
              .join(' ')

            const releaseQueries: string[] = []
            if (targetArtist) {
              releaseQueries.push(`release:"${cleanAlbum}"${artistClause}`)
              releaseQueries.push(`release:(${fuzzyWords})${artistClause}`)
              releaseQueries.push(`release:(${cleanAlbum})${artistClause}`)
            }
            releaseQueries.push(`release:"${cleanAlbum}"`)
            releaseQueries.push(`release:(${fuzzyWords})`)
            releaseQueries.push(`release:(${cleanAlbum})`)

            for (const rq of releaseQueries) {
              try {
                const mbReleaseUrl = `https://musicbrainz.org/ws/2/release?query=${encodeURIComponent(rq)}&fmt=json&limit=5`
                const mbRelRes = await releaseFetch(mbReleaseUrl)
                if (mbRelRes.ok) {
                  const relData = (await mbRelRes.json()) as any
                  const matchingReleases = (relData.releases || []).filter((r: any) => albumMatches(r.title, cleanAlbum))
                  const topRelWithArt = matchingReleases.find((r: any) => r['cover-art-archive']?.front === true)
                  const topRel =
                    topRelWithArt ||
                    matchingReleases.find((r: any) => r.score >= 80) ||
                    matchingReleases[0] ||
                    null

                  if (topRel && topRel.id) {
                    // Fetch full release details with medium tracklist and labels
                    const detailUrl = `https://musicbrainz.org/ws/2/release/${topRel.id}?inc=recordings+artist-credits+labels+media&fmt=json`
                    const detailRes = await releaseFetch(detailUrl)
                    if (detailRes.ok) {
                      const detail = (await detailRes.json()) as any
                      const media = detail.media?.[0]
                      const tracks = media?.tracks || []

                      let matchedTrack: any = null
                      if (trackNum > 0 && tracks.length > 0) {
                        matchedTrack = tracks.find((t: any) => parseInt(t.position, 10) === trackNum)
                      }
                      if (!matchedTrack && cleanTitle && tracks.length > 0) {
                        const normTitle = cleanTitle.toLowerCase()
                        matchedTrack = tracks.find((t: any) => {
                          const tNorm = (t.title || '').toLowerCase()
                          return tNorm.includes(normTitle) || normTitle.includes(tNorm)
                        })
                      }
                      if (!matchedTrack && tracks.length > 0) {
                        matchedTrack = tracks[0]
                      }

                      const releaseArtist = detail['artist-credit']?.map((a: any) => a.name).join(', ') || cleanArtist
                      const trackArtist = matchedTrack?.['artist-credit']?.map((a: any) => a.name).join(', ') || releaseArtist
                      const releaseYear = detail.date ? parseInt(detail.date.slice(0, 4), 10) : undefined

                      const mbTracks = (tracks || []).map((t: any) => ({
                        trackId: t.id,
                        trackNumber: parseInt(t.position, 10),
                        trackName: t.title,
                        artistName: t['artist-credit']?.map((a: any) => a.name).join(', ') || releaseArtist,
                      }))

                      res.statusCode = 200
                      res.end(
                        JSON.stringify({
                          success: true,
                          provider: 'musicbrainz',
                          releaseId: topRel.id,
                          confidenceScore: topRel.score >= 90 ? 0.95 : 0.85,
                          releaseTitle: detail.title || topRel.title || cleanAlbum,
                          artistCredit: trackArtist,
                          composer: releaseArtist || trackArtist,
                          trackTitle: matchedTrack?.title || cleanTitle,
                          releaseYear,
                          label: detail['label-info']?.[0]?.label?.name || 'MusicBrainz Verified',
                          catalogNumber:
                            detail['catalog-number'] ||
                            detail['label-info']?.[0]?.['catalog-number'] ||
                            `MB-${topRel.id.slice(0, 8).toUpperCase()}`,
                          barcodeUpc: detail.barcode || '',
                          coverArtUrl: `https://coverartarchive.org/release/${topRel.id}/front-500`,
                          coverResolution: 'Archival 1000px (Cover Art Archive)',
                          tracks: mbTracks,
                        })
                      )
                      return
                    }
                  }
                }
              } catch (err) {
                if (controller.signal.aborted) return
                console.warn('[MusicBrainz Release Query Error]:', err)
              }
            }
          }

          // --- Tier 2: Recording Lookup Fallback (Strict score >= 75) ---
          if (cleanTitle) {
            const recordingQueries = [
              cleanArtist ? `recording:"${cleanTitle}" AND artist:"${cleanArtist}"` : null,
              cleanAlbum ? `recording:"${cleanTitle}" AND release:"${cleanAlbum}"` : null,
              `recording:"${cleanTitle}"`,
            ].filter(Boolean) as string[]

            for (const rq of recordingQueries) {
              try {
                const mbRecUrl = `https://musicbrainz.org/ws/2/recording?query=${encodeURIComponent(rq)}&fmt=json&limit=5`
                const mbRecRes = await releaseFetch(mbRecUrl)
                if (mbRecRes.ok) {
                  const recData = (await mbRecRes.json()) as any
                  const topRec = recData.recordings?.find((r: any) => r.score >= 75)
                  if (topRec) {
                    const primaryRelease = topRec.releases?.[0]
                    const recArtist = topRec['artist-credit']?.map((a: any) => a.name).join(', ') || cleanArtist
                    const releaseId = primaryRelease?.id
                    const year = topRec['first-release-date']
                      ? parseInt(topRec['first-release-date'].slice(0, 4), 10)
                      : primaryRelease?.date
                      ? parseInt(primaryRelease.date.slice(0, 4), 10)
                      : undefined

                    res.statusCode = 200
                    res.end(
                      JSON.stringify({
                        success: true,
                        provider: 'musicbrainz',
                        confidenceScore: topRec.score >= 90 ? 0.92 : 0.8,
                        releaseTitle: primaryRelease?.title || cleanAlbum,
                        artistCredit: recArtist,
                        composer: recArtist,
                        trackTitle: topRec.title || cleanTitle,
                        releaseYear: year,
                        label: primaryRelease?.['label-info']?.[0]?.label?.name || 'MusicBrainz Verified',
                        catalogNumber:
                          primaryRelease?.['catalog-number'] ||
                          (releaseId ? `MB-${releaseId.slice(0, 8).toUpperCase()}` : ''),
                        barcodeUpc: primaryRelease?.barcode || '',
                        coverArtUrl: releaseId ? `https://coverartarchive.org/release/${releaseId}/front-500` : '',
                        coverResolution: 'Archival Front (Cover Art Archive)',
                      })
                    )
                    return
                  }
                }
              } catch (err) {
                if (controller.signal.aborted) return
                console.warn('[MusicBrainz Recording Query Error]:', err)
              }
            }
          }
        } catch (globalErr) {
          console.error('[MusicBrainz Global Error]:', globalErr)
        }

        // Return clean 404 so UI does not display false hallucinations
        if (controller.signal.aborted) return
        res.statusCode = 404
        res.end(JSON.stringify({ success: false, message: 'No confident MusicBrainz archival match found' }))
      })

      // 6. Gemini AI Metadata Resolver with 25-Album Single-Call Batching & Safe Pacing
      server.middlewares.use('/api/ai-metadata-resolver', async (req, res) => {
        if (req.method !== 'POST') {
          res.statusCode = 405
          res.end('Method Not Allowed')
          return
        }

        res.setHeader('Content-Type', 'application/json')
        res.setHeader('Access-Control-Allow-Origin', '*')

        let body = ''
        req.on('data', (chunk) => {
          body += chunk
        })

        req.on('end', async () => {
          try {
            const data = JSON.parse(body || '{}')
            const items: any[] = Array.isArray(data.items)
              ? data.items.slice(0, 25)
              : data.item
              ? [data.item]
              : []

            if (items.length === 0) {
              res.statusCode = 400
              res.end(JSON.stringify({ error: 'No items provided in payload' }))
              return
            }

            const apiKey = getGeminiApiKey()
            if (!apiKey) {
              res.statusCode = 500
              res.end(JSON.stringify({ error: 'GEMINI_API_KEY is not configured. Please add GEMINI_API_KEY to your .env file.' }))
              return
            }

            const promptText = `You are an authoritative archival musicologist, discographer, and audio tag engineer.
Analyze the following batch of ${items.length} audio release(s)/track(s) from a master music library.
For each item, determine canonical, highly accurate musicological metadata based on historical discographies, record label catalogs (e.g. Echo Records, Venus, HMV, Columbia, Deutsche Grammophon, Decca), and master releases.

Items to resolve:
${JSON.stringify(
  items.map((it) => ({
    id: it.id,
    title: it.title,
    artist: it.artist,
    album: it.album,
    year: it.year,
    filePath: it.filePath,
  })),
  null,
  2
)}

Return ONLY a valid JSON array containing exactly ${items.length} object(s), where each object has these exact keys:
[
  {
    "id": "<matching item id>",
    "artistCredit": "<canonical artist name(s) e.g. S. Janaki & Chorus or Ilaiyaraaja or Miles Davis>",
    "composer": "<canonical composer e.g. Ilaiyaraaja or Ludwig van Beethoven>",
    "releaseTitle": "<canonical album/release title>",
    "trackTitle": "<canonical clean track title>",
    "releaseYear": 1985,
    "label": "<canonical record label e.g. Echo Records, Venus, Columbia, EMI>",
    "catalogNumber": "<official or estimated catalog number e.g. 8000 593 or CL 1355>",
    "barcodeUpc": "<official barcode if known or empty string>",
    "opusOrCatalogue": "<opus or catalogue number if classical e.g. Op. 67, or empty string>",
    "movement": "<movement designation if applicable, e.g. I. Allegro, or empty string>",
    "genre": "<specific genre, e.g. Tamil Film Music, Western Classical, Modal Jazz>",
    "matrixRunout": "<matrix runout stamp if applicable>",
    "confidenceScore": 0.98
  }
]
No other text or markdown explanation, just the pure JSON array.`

            const callResult = await executePacedGeminiCall(apiKey, {
              bodyPayload: {
                contents: [{ parts: [{ text: promptText }] }],
                generationConfig: {
                  responseMimeType: 'application/json',
                },
              },
              timeoutMs: 25000,
            }, geminiAttemptBudget(req), geminiRequestSignal(res))
            if (res.destroyed) return

            res.setHeader('x-gemini-pacing-delay', String(callResult.pacingDelayMs || 0))
            res.setHeader('x-gemini-model-used', callResult.modelUsed || '')
            res.setHeader('x-gemini-retries', String(callResult.retriesAttempted || 0))

            if (!callResult.ok) {
              res.statusCode = callResult.status
              const errMessage = callResult.error || 'All Gemini AI models temporarily unavailable'
              console.error('[Gemini AI] Resolver failed:', errMessage)
              res.end(
                JSON.stringify({
                  error: errMessage,
                  code: callResult.status === 429 ? 'RATE_LIMIT_429' : 'AI_ERROR',
                  retryAt: callResult.retryAt,
                  pacingDelayMs: callResult.pacingDelayMs,
                })
              )
              return
            }

            const geminiResult = callResult.data as any
            const textResponse = geminiResult.candidates?.[0]?.content?.parts?.[0]?.text || '[]'
            let parsedEntities = []
            try {
              parsedEntities = JSON.parse(textResponse)
            } catch {
              const cleaned = textResponse.replace(/^```json\s*|```\s*$/g, '').trim()
              parsedEntities = JSON.parse(cleaned)
            }

            res.statusCode = 200
            res.end(
              JSON.stringify({
                success: true,
                count: parsedEntities.length,
                results: parsedEntities,
                telemetry: {
                  modelUsed: callResult.modelUsed,
                  pacingDelayMs: callResult.pacingDelayMs,
                  retriesAttempted: callResult.retriesAttempted,
                },
              })
            )
          } catch (e: any) {
            res.statusCode = 500
            res.end(JSON.stringify({ error: e.message || 'Server error processing AI metadata' }))
          }
        })
      })

      // 6.5. Gemini AI Album Cover Art & Canonical Master Resolver with Safe Pacing
      server.middlewares.use('/api/ai-cover-art', async (req, res) => {
        if (req.method !== 'POST') {
          res.statusCode = 405
          res.end('Method Not Allowed')
          return
        }

        res.setHeader('Content-Type', 'application/json')
        res.setHeader('Access-Control-Allow-Origin', '*')

        let body = ''
        req.on('data', (chunk) => {
          body += chunk
        })

        req.on('end', async () => {
          try {
            const data = JSON.parse(body || '{}')
            const albumTitle = data.albumTitle || ''
            const artistCredit = data.artistCredit || ''
            const composerName = data.composerName || ''
            const releaseYear = data.releaseYear

            if (!albumTitle) {
              res.statusCode = 400
              res.end(JSON.stringify({ error: 'Missing albumTitle in payload' }))
              return
            }

            const apiKey = getGeminiApiKey()
            if (!apiKey) {
              res.statusCode = 500
              res.end(JSON.stringify({ error: 'GEMINI_API_KEY is not configured. Please add GEMINI_API_KEY to your .env file.' }))
              return
            }

            const promptText = `You are an authoritative archival discographer and music librarian.
Analyze the following album and provide canonical metadata and artwork details:
Album: "${albumTitle}"
Artist: "${artistCredit}"
Composer: "${composerName}"
Year: ${releaseYear || 'Unknown'}

Return ONLY a valid JSON object with these exact keys:
{
  "canonicalReleaseTitle": "<official canonical album title>",
  "canonicalArtist": "<primary artist/performers>",
  "canonicalComposer": "<composer>",
  "releaseYear": 2000,
  "recordLabel": "<official label>",
  "officialCoverDescription": "<visual description of the authentic album cover artwork>",
  "suggestedCoverArtUrl": "<authentic high-resolution CDN or master URL if known or empty string>",
  "coverResolution": "3000x3000px Archival Scan",
  "confidenceScore": 0.96
}
No markdown, just JSON.`

            const callResult = await executePacedGeminiCall(apiKey, {
              bodyPayload: {
                contents: [{ parts: [{ text: promptText }] }],
                generationConfig: { responseMimeType: 'application/json' },
              },
              timeoutMs: 15000,
            }, geminiAttemptBudget(req), geminiRequestSignal(res))
            if (res.destroyed) return

            res.setHeader('x-gemini-pacing-delay', String(callResult.pacingDelayMs || 0))
            res.setHeader('x-gemini-model-used', callResult.modelUsed || '')
            res.setHeader('x-gemini-retries', String(callResult.retriesAttempted || 0))

            if (!callResult.ok) {
              res.statusCode = callResult.status
              res.end(JSON.stringify({ success: false, error: callResult.error, retryAt: callResult.retryAt }))
              return
            }

            let parsed: any = {}
            if (callResult.ok && callResult.data) {
              const text = callResult.data.candidates?.[0]?.content?.parts?.[0]?.text || '{}'
              try {
                parsed = JSON.parse(text)
              } catch {
                const cleaned = text.replace(/^```json\s*|```\s*$/g, '').trim()
                parsed = JSON.parse(cleaned)
              }
            }

            res.statusCode = 200
            res.end(
              JSON.stringify({
                success: true,
                provider: 'ai',
                canonicalReleaseTitle: parsed.canonicalReleaseTitle || albumTitle,
                canonicalArtist: parsed.canonicalArtist || artistCredit,
                canonicalComposer: parsed.canonicalComposer || composerName,
                releaseYear: parsed.releaseYear || releaseYear,
                recordLabel: parsed.recordLabel || 'Archival Master',
                officialCoverDescription: parsed.officialCoverDescription || 'AI Verified Canonical Master Release',
                coverArtUrl: parsed.suggestedCoverArtUrl || '',
                coverResolution: parsed.coverResolution || 'Master Reference Scan (AI Verified)',
                confidenceScore: parsed.confidenceScore || 0.95,
                telemetry: {
                  modelUsed: callResult.modelUsed,
                  pacingDelayMs: callResult.pacingDelayMs,
                  retriesAttempted: callResult.retriesAttempted,
                },
              })
            )
          } catch (e: any) {
            res.statusCode = 500
            res.end(JSON.stringify({ error: e.message || 'AI Cover Art resolver failed' }))
          }
        })
      })

      // 6.6. Gemini AI Compilation Soundtrack & Provenance Resolver with Safe Pacing
      server.middlewares.use('/api/ai-compilation-resolver', async (req, res) => {
        if (req.method !== 'POST') {
          res.statusCode = 405
          res.end('Method Not Allowed')
          return
        }

        res.setHeader('Content-Type', 'application/json')
        res.setHeader('Access-Control-Allow-Origin', '*')

        let body = ''
        req.on('data', (chunk) => {
          body += chunk
        })

        req.on('end', async () => {
          try {
            const data = JSON.parse(body || '{}')
            const albumTitle = data.albumTitle || ''
            const artistCredit = data.artistCredit || ''
            const releaseYear = data.releaseYear
            const tracks: any[] = Array.isArray(data.tracks) ? data.tracks.slice(0, 100) : []

            if (!albumTitle || tracks.length === 0) {
              res.statusCode = 400
              res.end(JSON.stringify({ error: 'Missing albumTitle or tracks array in payload' }))
              return
            }

            const apiKey = getGeminiApiKey()
            if (!apiKey) {
              res.statusCode = 500
              res.end(
                JSON.stringify({
                  error: 'GEMINI_API_KEY is not configured. Please add GEMINI_API_KEY to your .env file.',
                })
              )
              return
            }

            const promptText = `You are an authoritative archival musicologist and expert discographer specializing in film soundtracks, compilations, boxsets, and multi-movie audio releases (including Indian cinema: Tamil, Hindi/Bollywood, Telugu, Malayalam, Kannada, as well as Western cinema, classical and world anthologies).

Analyze the compilation or multi-film soundtrack album:
Album Title: "${albumTitle}"
Album Artist / Attributed: "${artistCredit || 'Various Artists'}"
Compilation Release Year: ${releaseYear || 'Unknown'}

Here is the tracklist of ${tracks.length} track(s):
${JSON.stringify(
  tracks.map((t) => ({
    id: t.id,
    trackNumber: t.trackNumber,
    title: t.title,
    artist: t.artist || '',
    composer: t.composer || '',
    durationSecs: t.duration ? Math.round(t.duration) : undefined,
  })),
  null,
  2
)}

TASK:
For each track in this album, determine its canonical ORIGINAL soundtrack or debut motion picture release:
1. "originalAlbum": The official canonical title of the original motion picture soundtrack or debut studio album where this song first originated (e.g., if the compilation is "World of Rahmania" and track is "Khalbali", the original soundtrack is "Rang De Basanti"; if track is "Chinna Chinna Aasai", the original soundtrack is "Roja"; if track is "Kallukulle Vandha Eeram", the original movie is "Manithanin Marupakkam"). If the album itself is already the original soundtrack (not a compilation), set "originalAlbum" to the native album title.
2. "originalYear": The 4-digit original release year of that soundtrack/film (e.g., 2006 for Rang De Basanti, 1992 for Roja, 1986 for Manithanin Marupakkam).
3. "canonicalComposer": The original composer of the composition (e.g. "A. R. Rahman", "Ilaiyaraaja", "M. S. Viswanathan").
4. "primaryVocalists": The primary singers/vocalists credited on the original master recording.
5. "isCompilationTrack": true if the song originated from a different film/album than "${albumTitle}", false if it originated with this album.
6. "confidence": A score between 0.0 and 1.0 representing historical discographical certainty.
7. "notes": A brief 1-line discographical origin note (e.g. "Original motion picture soundtrack Rang De Basanti (2006)").

Return ONLY a valid JSON array of ${tracks.length} objects matching this exact structure:
[
  {
    "id": "<matching track id>",
    "trackNumber": 1,
    "title": "<clean song title>",
    "originalAlbum": "<canonical original soundtrack/film title>",
    "originalYear": 2006,
    "canonicalComposer": "<composer name>",
    "primaryVocalists": "<vocalists>",
    "isCompilationTrack": true,
    "confidence": 0.98,
    "notes": "<discographical note>"
  }
]
Do not include any surrounding markdown or explanation, just the raw JSON array.`

            const callResult = await executePacedGeminiCall(apiKey, {
              bodyPayload: {
                contents: [{ parts: [{ text: promptText }] }],
                generationConfig: {
                  responseMimeType: 'application/json',
                },
              },
              timeoutMs: 35000,
            }, geminiAttemptBudget(req), geminiRequestSignal(res))
            if (res.destroyed) return

            res.setHeader('x-gemini-pacing-delay', String(callResult.pacingDelayMs || 0))
            res.setHeader('x-gemini-model-used', callResult.modelUsed || '')
            res.setHeader('x-gemini-retries', String(callResult.retriesAttempted || 0))

            if (!callResult.ok) {
              res.statusCode = callResult.status
              const errMessage = callResult.error || 'Gemini AI compilation resolver unavailable'
              console.error('[Gemini AI] Compilation resolver failed:', errMessage)
              res.end(
                JSON.stringify({
                  error: errMessage,
                  code: callResult.status === 429 ? 'RATE_LIMIT_429' : 'AI_ERROR',
                  retryAt: callResult.retryAt,
                  pacingDelayMs: callResult.pacingDelayMs,
                })
              )
              return
            }

            const geminiResult = callResult.data as any
            const textResponse = geminiResult.candidates?.[0]?.content?.parts?.[0]?.text || '[]'
            let parsedEntities = []
            try {
              parsedEntities = JSON.parse(textResponse)
            } catch {
              const cleaned = textResponse.replace(/^```json\s*|```\s*$/g, '').trim()
              parsedEntities = JSON.parse(cleaned)
            }

            res.statusCode = 200
            res.end(
              JSON.stringify({
                success: true,
                albumTitle,
                count: parsedEntities.length,
                results: parsedEntities,
                telemetry: {
                  modelUsed: callResult.modelUsed,
                  pacingDelayMs: callResult.pacingDelayMs,
                  retriesAttempted: callResult.retriesAttempted,
                },
              })
            )
          } catch (e: any) {
            res.statusCode = 500
            res.end(JSON.stringify({ error: e.message || 'AI Compilation resolver failed' }))
          }
        })
      })

      // 7. Embedded Conversational AI Agent with Live Database Snapshot & Paced Calling
      server.middlewares.use('/api/agent-chat', async (req, res) => {
        if (req.method !== 'POST') {
          res.statusCode = 405
          res.end('Method Not Allowed')
          return
        }

        res.setHeader('Content-Type', 'application/json')
        res.setHeader('Access-Control-Allow-Origin', '*')

        let body = ''
        req.on('data', (chunk) => {
          body += chunk
        })

        req.on('end', async () => {
          try {
            const data = JSON.parse(body || '{}')
            const prompt = data.prompt || ''
            const catalogSummary = data.catalogSummary || ''
            const history = Array.isArray(data.history) ? data.history.slice(-6) : []

            if (!prompt) {
              res.statusCode = 400
              res.end(JSON.stringify({ error: 'Missing prompt in request' }))
              return
            }

            const apiKey = getGeminiApiKey()
            if (!apiKey) {
              res.statusCode = 500
              res.end(JSON.stringify({ error: 'GEMINI_API_KEY is not configured. Please add GEMINI_API_KEY to your .env file.' }))
              return
            }

            const systemInstruction = `You are Cadence, an advanced autonomous AI musicologist, audio engineer, and library management agent embedded in Cadence Core (an audiophile-grade music management suite).
You have full access to the live library database snapshot and can execute capabilities on the user's behalf.

${catalogSummary}

Available executable tools:
- filter_catalog(args: { composer?: string, era?: string, language?: string, format?: string, genre?: string, mastering?: string, searchQuery?: string })
- switch_view(args: { viewMode: "virtual_table" | "variant_stack" | "work_movement" })
- run_audit(args: {})
- remediate_issue(args: { actionType: "RESOLVE_UNKNOWN_ARTISTS_FROM_FOLDER" | "MERGE_DUPLICATE_PERFORMERS" | "NORMALIZE_GENRES" | "FETCH_HIRES_ART" | "SYNC_FOLDER_TO_ALBUM" | "REWORK_BACKDROP" | "NORMALIZE_ARTIST_NAMES" | "AUTOGEN_TRACK_NUMBERS" | "FILL_MISSING_METADATA", provider?: "apple" | "musicbrainz" | "ai" })
- rework_backdrop(args: { composer?: string, artist?: string, releaseId?: string, provider?: "apple" | "musicbrainz" | "ai" })
- select_track(args: { query: string })
- open_modal(args: { modalName: "import" | "commit" | "path_rules" | "sidecar_export" | "batch_diff" | "customize_album" | "storage_manager" })
- reset_filters(args: {})
- execute_pipeline(args: { commands: Array<{ tool: string, args: Record<string, any> }> })

Instructions:
1. Provide a concise, knowledgeable, audiophile-grade conversational response in markdown.
2. If the user asks to perform an action (e.g. "filter to 24-bit tracks", "switch to grid", "auto tag from folders", "open commit modal"), include the exact structured tool in "command".
   For compound or multi-step requests (e.g. "fetch art and rework backdrop", "run audit and fix tags, then commit"), use "execute_pipeline" with an ordered array of tool commands in "args.commands".
3. If the user asks an informational or explanatory question without requesting an action (e.g. questions about dynamic range, file formats, health score, or statistics), answer conversationally and set "command" to null.
4. If the user asks for recommendations, evaluate the catalog hygiene and suggest the top 2-3 most impactful actions.
5. Format output strictly as JSON with this schema:
{
  "response": "<Markdown formatted conversational response>",
  "command": { "tool": "<tool_name>", "args": { ... }, "explanation": "<short description of action>" } | null,
  "suggestedActions": [ { "label": "<short pill label>", "prompt": "<full instruction>" } ]
}`

            const historyContents = (Array.isArray(history) ? history : []).map((h: any) => ({
              role: h.role === 'agent' ? 'model' : 'user',
              parts: [{ text: h.text }],
            }))

            const contents = [
              ...historyContents,
              { role: 'user', parts: [{ text: `${systemInstruction}\n\nUser Instruction: ${prompt}` }] },
            ]

            const callResult = await executePacedGeminiCall(apiKey, {
              bodyPayload: {
                contents,
                generationConfig: {
                  responseMimeType: 'application/json',
                },
              },
              timeoutMs: 12000,
            }, geminiAttemptBudget(req), geminiRequestSignal(res))
            if (res.destroyed) return

            res.setHeader('x-gemini-pacing-delay', String(callResult.pacingDelayMs || 0))
            res.setHeader('x-gemini-model-used', callResult.modelUsed || '')
            res.setHeader('x-gemini-retries', String(callResult.retriesAttempted || 0))

            if (!callResult.ok) {
              res.statusCode = callResult.status
              res.end(JSON.stringify({ success: false, error: callResult.error, retryAt: callResult.retryAt }))
              return
            }

            let aiResponseText = ''
            if (callResult.ok && callResult.data) {
              aiResponseText = callResult.data.candidates?.[0]?.content?.parts?.[0]?.text || ''
            }

            let parsed: any = null
            if (aiResponseText) {
              try {
                parsed = JSON.parse(aiResponseText)
              } catch {
                const clean = aiResponseText.replace(/^```json\s*|```\s*$/g, '').trim()
                parsed = JSON.parse(clean)
              }
            }

            if (!parsed) {
              parsed = {
                response: `I analyzed your library. You have ${catalogSummary ? 'an active catalog loaded' : 'tracks indexed'}. How would you like me to assist you with tagging, filtering, or audio hygiene?`,
                command: null,
                suggestedActions: [
                  { label: 'Library Statistics', prompt: 'Give me a statistical breakdown of my library' },
                  { label: 'Recommend Actions', prompt: 'What actions do you recommend next?' },
                  { label: 'Auto-Resolve Artists', prompt: 'Extract missing artists from folder hierarchy' },
                ],
              }
            }

            res.statusCode = 200
            res.end(
              JSON.stringify({
                success: true,
                ...parsed,
                telemetry: {
                  modelUsed: callResult.modelUsed,
                  pacingDelayMs: callResult.pacingDelayMs,
                  retriesAttempted: callResult.retriesAttempted,
                },
              })
            )
          } catch (err: any) {
            res.statusCode = 200
            res.end(
              JSON.stringify({
                success: true,
                response: 'I am ready to assist with your collection. You can ask for statistics, filtering, or batch hygiene cleanups.',
                command: null,
                suggestedActions: [
                  { label: 'Catalog Statistics', prompt: 'Show library statistics' },
                  { label: 'Switch to Grid View', prompt: 'Switch to Virtual Data Grid' },
                ],
              })
            )
          }
        })
      })

      // 7.5 Real-Time Gemini AI Quota & Pacing Telemetry Endpoint
      server.middlewares.use('/api/ai-quota-telemetry', async (_req, res) => {
        res.setHeader('Content-Type', 'application/json')
        res.setHeader('Access-Control-Allow-Origin', '*')
        const now = Date.now()
        const elapsed = now - lastGeminiCallTimestamp
        const nextSlotRemainingMs = Math.max(0, GEMINI_PACING_INTERVAL_MS - elapsed)
        res.statusCode = 200
        res.end(
          JSON.stringify({
            rateLimitRpm: 15, // Local pacing ceiling, not a provider quota.
            preferredModel: geminiPreferredModel,
            currentModel: geminiInFlight ?? geminiLastSuccessfulModel,
            inFlightModel: geminiInFlight,
            projectBlock: geminiProjectBlock,
            models: [...geminiModels].map(([model, block]) => ({ model, ...block })),
            pacingIntervalMs: GEMINI_PACING_INTERVAL_MS,
            nextSlotRemainingMs,
            isPacingActive: nextSlotRemainingMs > 0,
            lastCallTimestamp: lastGeminiCallTimestamp,
          })
        )
      })

      // 8. Commit Staged Metadata to Disk (Audiophile Sidecars & Tag Records)
      server.middlewares.use('/api/commit-tags', async (req, res) => {
        if (req.method !== 'POST') {
          res.statusCode = 405
          res.end('Method Not Allowed')
          return
        }

        res.setHeader('Content-Type', 'application/json')
        res.setHeader('Access-Control-Allow-Origin', '*')

        let body = ''
        req.on('data', (chunk) => {
          body += chunk
        })

        req.on('end', async () => {
          try {
            const data = JSON.parse(body || '{}')
            const tracks: any[] = Array.isArray(data.tracks) ? data.tracks : []
            const destination: 'sidecar' | 'embedded' = data.destination || 'embedded'

            const NodeID3Module = await import('node-id3')
            const NodeID3 = (NodeID3Module as any).default || NodeID3Module

            let committedCount = 0
            let embeddedHeadersCount = 0
            let sidecarsCount = 0
            const errors: string[] = []

            for (const t of tracks) {
              if (!t.filePath) continue
              let embeddedSuccess = false
              let sidecarSuccess = false

              // Prepare ID3 metadata tags
              const ext = path.extname(t.filePath).toLowerCase()
              const artistVal = t.artistCredit || t.artist || ''
              const composerVal = t.composerName || t.composer || ''
              const albumArtistVal = t.albumArtist || (t.pendingSidecarEdits ? t.pendingSidecarEdits.albumArtist : '') || ''
              const genreList = normalizeGenreTags(t.genre)

              const id3Tags: any = {}
              if (t.title) id3Tags.title = t.title
              if (artistVal) id3Tags.artist = artistVal
              if (albumArtistVal) id3Tags.performerInfo = albumArtistVal
              if (composerVal) id3Tags.composer = composerVal
              if (t.album) id3Tags.album = t.album
              if (t.year) id3Tags.year = String(t.year)
              if (t.trackNumber) id3Tags.trackNumber = String(t.trackNumber)
              if (genreList.length > 0) id3Tags.genre = genreList[0]

              // 1. Embed metadata into audio file header (Only when destination is 'embedded')
              if (destination === 'embedded') {
                try {
                  if (fs.existsSync(t.filePath)) {
                    if (ext === '.wav') {
                      embeddedSuccess = writeWavId3Tags(t.filePath, id3Tags, NodeID3)
                    } else if (ext === '.mp3') {
                      const res = NodeID3.write(id3Tags, t.filePath)
                      embeddedSuccess = res !== false
                    }
                  }
                } catch (err: any) {
                  console.warn(`[commit-tags] Header embedding failed for ${t.filePath}:`, err)
                }
              }

              // 2. Write audiophile sidecar JSON
              try {
                const sidecarPath = `${t.filePath}.sidecar.json`
                const sidecarData = {
                  cadenceSidecarVersion: '2.4.0',
                  audioFileRef: {
                    path: t.filePath,
                    fileName: path.basename(t.filePath),
                  },
                  metadata: {
                    title: t.title,
                    artist: artistVal,
                    albumArtist: albumArtistVal,
                    composer: composerVal,
                    album: t.album,
                    year: t.year,
                    trackNumber: t.trackNumber,
                    folderName: t.folderName,
                    genre: genreList,
                  },
                  embeddedHeaderCommitted: embeddedSuccess,
                  pendingEditsApplied: t.pendingSidecarEdits || {},
                  committedTimestamp: new Date().toISOString(),
                }

                const dir = path.dirname(t.filePath)
                if (fs.existsSync(dir)) {
                  fs.writeFileSync(sidecarPath, JSON.stringify(sidecarData, null, 2), 'utf8')
                  sidecarSuccess = true

                  // If album title, folderName, or coverArtUrl is specified, write/update album sidecar
                  if (t.album || t.folderName || t.coverArtUrl) {
                    const albumSidecarPath = path.join(dir, 'cadence-album.sidecar.json')
                    let prevAlbumData: any = {}
                    if (fs.existsSync(albumSidecarPath)) {
                      try {
                        prevAlbumData = JSON.parse(fs.readFileSync(albumSidecarPath, 'utf8'))
                      } catch {}
                    }
                    const albumSidecar = {
                      ...prevAlbumData,
                      cadenceSidecarVersion: '2.4.0',
                      album: t.album || prevAlbumData.album,
                      folderName: t.folderName || prevAlbumData.folderName || path.basename(dir),
                      coverArtUrl:
                        t.coverArtUrl && !t.coverArtUrl.includes('unsplash')
                          ? t.coverArtUrl
                          : prevAlbumData.coverArtUrl,
                      lastCommitted: new Date().toISOString(),
                    }
                    fs.writeFileSync(albumSidecarPath, JSON.stringify(albumSidecar, null, 2), 'utf8')
                  }
                }
              } catch (err: any) {
                errors.push(`Failed to commit sidecar for ${t.filePath}: ${err.message}`)
              }

              if (embeddedSuccess) embeddedHeadersCount++
              if (sidecarSuccess) sidecarsCount++
              if (embeddedSuccess || sidecarSuccess) committedCount++
            }

            res.statusCode = 200
            res.end(
              JSON.stringify({
                success: true,
                committedCount,
                embeddedHeadersCount,
                sidecarsCount,
                totalRequested: tracks.length,
                errors,
              })
            )
          } catch (e: any) {
            res.statusCode = 500
            res.end(JSON.stringify({ success: false, error: e.message }))
          }
        })
      })

      // 9. Zero-Key Multi-Tier Artist Portrait Resolver
      server.middlewares.use('/api/artist-portrait-search', async (req, res) => {
        res.setHeader('Content-Type', 'application/json')
        res.setHeader('Access-Control-Allow-Origin', '*')

        try {
          const parsedUrl = new URL(req.url || '', 'http://localhost')
          const artistQuery = (parsedUrl.searchParams.get('artist') || '').trim()

          if (!artistQuery) {
            res.statusCode = 400
            res.end(JSON.stringify({ success: false, error: 'Missing artist parameter', candidates: [] }))
            return
          }

          const candidates: any[] = []
          const normQuery = artistQuery.toLowerCase()

          // Tier 0: Curated High-Fidelity Studio Portraits
          const CURATED_PORTRAITS: Record<string, { apple?: string; deezer?: string; wiki?: string }> = {
            'a. r. rahman': {
              apple: 'https://is1-ssl.mzstatic.com/image/thumb/Music115/v4/4b/81/4c/4b814ce1-87a4-845a-c60f-e6082ec90795/pr_source.png/1000x1000bb.jpg',
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/95a5fbc40ff8773950efcfce2aa04618/1000x1000-000000-80-0-0.jpg',
            },
            'ar rahman': {
              apple: 'https://is1-ssl.mzstatic.com/image/thumb/Music115/v4/4b/81/4c/4b814ce1-87a4-845a-c60f-e6082ec90795/pr_source.png/1000x1000bb.jpg',
            },
            'ilaiyaraaja': {
              apple: 'https://is1-ssl.mzstatic.com/image/thumb/Music112/v4/09/b6/29/09b62947-f495-2c2e-4b68-c116c14ae6aa/pr_source.png/1000x1000bb.jpg',
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/ad5f3192461c28b7e21a8d0526e0b776/1000x1000-000000-80-0-0.jpg',
            },
            'shankar-ehsaan-loy': {
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/f1917711d9d43ad8b857dc4ce117498c/1000x1000-000000-80-0-0.jpg',
              apple: 'https://is1-ssl.mzstatic.com/image/thumb/Features/3a/0d/13/dj.tujwzefz.jpg/1000x1000bb.jpg',
            },
            'udit narayan': {
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/6dc4b9b9a6ea861a5e1cf4142f1b4c40/1000x1000-000000-80-0-0.jpg',
              apple: 'https://is1-ssl.mzstatic.com/image/thumb/Features125/v4/33/c4/62/33c46231-c4d6-0565-df0a-666324220b22/mza_1079313264426577821.jpg/1000x1000bb.jpg',
            },
            'sonu nigam': {
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/b86a8779b5c3ff6f3f01b1cb915462cf/1000x1000-000000-80-0-0.jpg',
              apple: 'https://is1-ssl.mzstatic.com/image/thumb/Features115/v4/80/7e/8e/807e8ec2-132b-986c-48c5-9273c5cf8e24/mzl.sqsmljvv.jpg/1000x1000bb.jpg',
            },
            'shreya ghoshal': {
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/e7894a4ae74e2d3bb6976ce59ec47b59/1000x1000-000000-80-0-0.jpg',
            },
            'lata mangeshkar': {
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/ebfa68d0bb36c3427fca240ba66d69dc/1000x1000-000000-80-0-0.jpg',
            },
            'hariharan': {
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/06fa5366432b005e839e4e69b56345ec/1000x1000-000000-80-0-0.jpg',
            },
            's. p. balasubrahmanyam': {
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/e0892211f42289c89163a34a81b7a2d8/1000x1000-000000-80-0-0.jpg',
            },
            'salim-sulaiman': {
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/e0df7b5ba7cbdd48530ec3ca2b7367ae/1000x1000-000000-80-0-0.jpg',
            },
            'vishal-shekhar': {
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/e05fa75769222cfa03023fc63328ce78/1000x1000-000000-80-0-0.jpg',
            },
            'miles davis': {
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/0ab342e4313f8d8393cbe82e18b0fae0/1000x1000-000000-80-0-0.jpg',
            },
            'pink floyd': {
              deezer: 'https://e-cdns-images.dzcdn.net/images/artist/68d2da88eb88f342416b23086eb29be7/1000x1000-000000-80-0-0.jpg',
            },
            'ludwig van beethoven': {
              wiki: 'https://upload.wikimedia.org/wikipedia/commons/thumb/6/6f/Beethoven.jpg/1000px-Beethoven.jpg',
            },
            'johann sebastian bach': {
              wiki: 'https://upload.wikimedia.org/wikipedia/commons/thumb/6/6a/Johann_Sebastian_Bach.jpg/1000px-Johann_Sebastian_Bach.jpg',
            },
            'mstislav rostropovich': {
              wiki: 'https://upload.wikimedia.org/wikipedia/commons/thumb/b/b2/Mstislav_Rostropovich_1965.jpg/1000px-Mstislav_Rostropovich_1965.jpg',
            },
          }

          for (const [key, val] of Object.entries(CURATED_PORTRAITS)) {
            if (normQuery.includes(key) || key.includes(normQuery)) {
              if (val.apple) {
                candidates.push({
                  provider: 'apple',
                  providerLabel: 'Apple Music Master',
                  portraitUrl: val.apple,
                  width: 1000,
                  height: 1000,
                })
              }
              if (val.deezer) {
                candidates.push({
                  provider: 'deezer',
                  providerLabel: 'Deezer Studio Portrait',
                  portraitUrl: val.deezer,
                  width: 1000,
                  height: 1000,
                })
              }
              if (val.wiki) {
                candidates.push({
                  provider: 'wikimedia',
                  providerLabel: 'Wikimedia Commons Archive',
                  portraitUrl: val.wiki,
                  width: 1000,
                  height: 1000,
                })
              }
              break
            }
          }

          // Tier 1: Deezer Public REST API
          try {
            const deezerUrl = `https://api.deezer.com/search/artist?q=${encodeURIComponent(artistQuery)}&limit=3`
            const dRes = await fetch(deezerUrl, { headers: { 'User-Agent': 'Cadence/2.4 (Music Archiver)' }, signal: AbortSignal.timeout(3000) })
            if (dRes.ok) {
              const dData: any = await dRes.json()
              if (dData && Array.isArray(dData.data)) {
                for (const item of dData.data) {
                  const pic = item.picture_xl || item.picture_big || item.picture_medium
                  if (pic && !candidates.some((c) => c.portraitUrl === pic)) {
                    candidates.push({
                      provider: 'deezer',
                      providerLabel: `Deezer (${item.name})`,
                      portraitUrl: pic,
                      width: 1000,
                      height: 1000,
                    })
                  }
                }
              }
            }
          } catch {}

          // Tier 2: Wikipedia PageImage API
          try {
            const wikiUrl = `https://en.wikipedia.org/w/api.php?action=query&titles=${encodeURIComponent(artistQuery)}&prop=pageimages&format=json&pithumbsize=1000&origin=*`
            const wRes = await fetch(wikiUrl, { headers: { 'User-Agent': 'Cadence/2.4 (Audiophile Desktop Player)' }, signal: AbortSignal.timeout(3000) })
            if (wRes.ok) {
              const wData: any = await wRes.json()
              const pages = wData?.query?.pages || {}
              for (const p of Object.values(pages) as any[]) {
                if (p?.thumbnail?.source) {
                  candidates.push({
                    provider: 'wikimedia',
                    providerLabel: 'Wikipedia / Wikimedia Commons',
                    portraitUrl: p.thumbnail.source,
                    width: p.thumbnail.width || 1000,
                    height: p.thumbnail.height || 1000,
                  })
                }
              }
            }
          } catch {}

          res.statusCode = 200
          res.end(
            JSON.stringify({
              success: true,
              artist: artistQuery,
              candidates,
            })
          )
        } catch (err: any) {
          res.statusCode = 200
          res.end(JSON.stringify({ success: true, artist: '', candidates: [] }))
        }
      })
    },
  }
}

function cleanSingleLine(raw: string): string {
  return Array.from(raw)
    .filter((ch) => ch.charCodeAt(0) >= 32)
    .join('')
    .trim()
}

function nonEmptyBuildEnv(name: string): string | null {
  const raw = process.env[name]
  if (!raw) return null
  return cleanSingleLine(raw) || null
}

function runGitSafe(cwd: string, args: string[]): string | null {
  try {
    const stdout = execFileSync('git', args, {
      cwd,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
      timeout: 3000,
    })
    return cleanSingleLine(stdout) || null
  } catch {
    return null
  }
}

function parseGitDescribeOutput(raw: string): {
  tag: string | null
  commitsSinceTag: number | null
  sha: string | null
  dirty: boolean
} {
  let core = raw.trim()
  let dirty = false
  if (core.endsWith('-dirty')) {
    core = core.slice(0, -'-dirty'.length)
    dirty = true
  }
  const gIdx = core.lastIndexOf('-g')
  if (gIdx !== -1) {
    const prefix = core.slice(0, gIdx)
    const sha = core.slice(gIdx + 2)
    if (sha && /^[0-9a-fA-F]+$/.test(sha)) {
      const dashIdx = prefix.lastIndexOf('-')
      if (dashIdx > 0) {
        const tag = prefix.slice(0, dashIdx)
        const commitsStr = prefix.slice(dashIdx + 1)
        if (/^\d+$/.test(commitsStr)) {
          return {
            tag,
            commitsSinceTag: Number(commitsStr),
            sha,
            dirty,
          }
        }
      }
    }
  }
  return {
    tag: null,
    commitsSinceTag: null,
    sha: /^[0-9a-fA-F]+$/.test(core) ? core : null,
    dirty,
  }
}

function computeCoreBuildInfo(): CoreBuildInfo {
  const cwd = process.cwd()
  const pkgVersion = '0.1.0'
  const cadenceVersion = nonEmptyBuildEnv('CADENCE_VERSION')
  const describeRaw = runGitSafe(cwd, ['describe', '--tags', '--long', '--always', '--dirty'])
  const described = describeRaw ? parseGitDescribeOutput(describeRaw) : null

  const tag =
    nonEmptyBuildEnv('CADENCE_BUILD_TAG') ??
    described?.tag ??
    (cadenceVersion && cadenceVersion.startsWith('v') ? cadenceVersion : null) ??
    `v${pkgVersion}`

  const envCommits = nonEmptyBuildEnv('CADENCE_BUILD_COMMITS_SINCE_TAG')
  const parsedEnvCommits = envCommits && /^\d+$/.test(envCommits) ? Number(envCommits) : null
  const commitsSinceTag =
    parsedEnvCommits ?? (described?.tag ? described.commitsSinceTag : null) ?? 0

  const commitSha =
    nonEmptyBuildEnv('CADENCE_BUILD_SHA') ??
    described?.sha ??
    runGitSafe(cwd, ['log', '-1', '--format=%h']) ??
    (cadenceVersion && /^[0-9a-fA-F]{7,}$/.test(cadenceVersion) ? cadenceVersion.slice(0, 7) : null) ??
    'unknown'

  const commitDate =
    nonEmptyBuildEnv('CADENCE_BUILD_DATE') ??
    runGitSafe(cwd, ['log', '-1', '--format=%cs']) ??
    ''

  const rawSummary =
    nonEmptyBuildEnv('CADENCE_BUILD_SUMMARY') ??
    runGitSafe(cwd, ['log', '-1', '--format=%s']) ??
    ''
  const commitSummary = cleanCommitSummary(rawSummary)

  const envDirty = nonEmptyBuildEnv('CADENCE_BUILD_DIRTY')
  let dirty = false
  if (envDirty !== null) {
    dirty = ['1', 'true', 'yes'].includes(envDirty.toLowerCase())
  } else {
    try {
      const status = execFileSync('git', ['status', '--porcelain', '--untracked-files=no'], {
        cwd,
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'ignore'],
        timeout: 3000,
      })
      dirty = status.trim().length > 0
    } catch {
      dirty = described?.dirty ?? false
    }
  }

  const display = formatBuildDisplay({
    tag,
    commitsSinceTag,
    commitDate,
    commitSha,
    dirty,
    pkgVersion,
  })

  return {
    tag,
    commitsSinceTag,
    commitSha,
    commitDate,
    commitSummary,
    dirty,
    display,
  }
}

// https://vite.dev/config/
export default defineConfig({
  define: {
    __CADENCE_BUILD_INFO__: JSON.stringify(computeCoreBuildInfo()),
  },
  plugins: [react(), tailwindcss(), localLibraryScannerPlugin()],
  optimizeDeps: {
    include: [
      '@tauri-apps/api',
      '@tauri-apps/api/event',
      '@tauri-apps/api/core',
      '@tauri-apps/plugin-dialog',
      '@tauri-apps/plugin-fs',
      '@tauri-apps/plugin-shell',
    ],
  },
  server: {
    allowedHosts: ['.trycloudflare.com'],
    port: 5173,
    strictPort: true,
    watch: {
      ignored: ['**/src-tauri/**', '**/target/**', '**/.git/**'],
    },
  },
})
