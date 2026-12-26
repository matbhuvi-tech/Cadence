import { invoke } from '@tauri-apps/api/core'
import { tauriBridge } from './tauriBridge'

export const RECOMMENDATION_HOST_STORAGE_KEY = 'cadence.recommendation.host.v1'
const RECOMMENDATION_TOKEN_STORAGE_KEY = 'cadence.recommendation.query-token.v1'

export function readRecommendationToken(origin: string): string {
  try {
    const saved = JSON.parse(window.localStorage.getItem(RECOMMENDATION_TOKEN_STORAGE_KEY) || 'null')
    return saved?.origin === origin && typeof saved.token === 'string' ? saved.token : ''
  } catch { return '' }
}

export function writeRecommendationToken(origin: string, token: string): void {
  try {
    if (!origin || !token.trim()) window.localStorage.removeItem(RECOMMENDATION_TOKEN_STORAGE_KEY)
    else window.localStorage.setItem(RECOMMENDATION_TOKEN_STORAGE_KEY, JSON.stringify({ origin, token: token.trim() }))
  } catch { /* Storage may be unavailable. */ }
}
export const RECOMMENDATION_HOST_CHANGED_EVENT = 'cadence:recommendation-host-changed'
export const RECOMMENDATION_VOICE_LANG_STORAGE_KEY = 'cadence.recommendation.voice_lang.v1'
export const RECOMMENDATION_VOICE_LANG_CHANGED_EVENT = 'cadence:recommendation-voice-lang-changed'
export const DEFAULT_RECOMMENDATION_PORT = 8443

export type RecommendationVoiceLanguage = '' | 'ta' | 'en'

function emitRecommendationVoiceLanguageChanged(language: RecommendationVoiceLanguage): void {
  try {
    if (typeof window !== 'undefined' && typeof window.dispatchEvent === 'function') {
      window.dispatchEvent(
        new CustomEvent(RECOMMENDATION_VOICE_LANG_CHANGED_EVENT, { detail: { language } }),
      )
    }
  } catch {
    // Ignore event dispatch errors in restricted environments.
  }
}

export function readRecommendationVoiceLanguage(): RecommendationVoiceLanguage {
  return 'en'
}

export function writeRecommendationVoiceLanguage(
  _language: string,
): RecommendationVoiceLanguage {
  const normalized: RecommendationVoiceLanguage = 'en'
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem(RECOMMENDATION_VOICE_LANG_STORAGE_KEY, normalized)
    }
  } catch {
    // Ignore storage write failures in restricted environments.
  }
  emitRecommendationVoiceLanguageChanged(normalized)
  return normalized
}

function emitRecommendationHostChanged(origin: string): void {
  try {
    if (typeof window !== 'undefined' && typeof window.dispatchEvent === 'function') {
      window.dispatchEvent(new CustomEvent(RECOMMENDATION_HOST_CHANGED_EVENT, { detail: { origin } }))
    }
  } catch {
    // Ignore event dispatch errors in restricted environments.
  }
}

const INVALID_HOST_ERROR =
  'Enter a valid IP address or host (e.g. 192.168.1.50 or https://192.168.1.50:8443).'

export function normalizeRecommendationHost(input: string): string {
  const trimmed = input.trim().replace(/\/+$/, '')
  if (!trimmed) return ''

  const hasScheme = /^https?:\/\//i.test(trimmed)
  const candidate = hasScheme ? trimmed : `https://${trimmed}`

  let url: URL
  try {
    url = new URL(candidate)
  } catch {
    throw new Error(INVALID_HOST_ERROR)
  }

  if ((url.protocol !== 'https:' && url.protocol !== 'http:') || url.username || url.password || url.pathname !== '/' || url.search || url.hash) {
    throw new Error(INVALID_HOST_ERROR)
  }

  if (url.protocol === 'https:' && url.port === '') {
    url.port = String(DEFAULT_RECOMMENDATION_PORT)
  }

  return url.origin
}

export function readRecommendationHost(): string {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      return window.localStorage.getItem(RECOMMENDATION_HOST_STORAGE_KEY)?.trim() ?? ''
    }
  } catch {
    // Ignore storage read failures in restricted environments.
  }
  return ''
}

export function writeRecommendationHost(rawInput: string, token?: string): string {
  const trimmed = rawInput.trim()
  if (!trimmed) {
    try {
      if (typeof window !== 'undefined' && window.localStorage) {
        window.localStorage.removeItem(RECOMMENDATION_HOST_STORAGE_KEY)
      }
    } catch {
      // Ignore storage write failures.
    }
    writeRecommendationToken('', '')
    emitRecommendationHostChanged('')
    return ''
  }

  const normalized = normalizeRecommendationHost(trimmed)
  if (readRecommendationHost() !== normalized) writeRecommendationToken('', '')
  if (token?.trim()) writeRecommendationToken(normalized, token)
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem(RECOMMENDATION_HOST_STORAGE_KEY, normalized)
    }
  } catch {
    // Ignore storage write failures.
  }
  emitRecommendationHostChanged(normalized)
  return normalized
}

export function formatRecommendationHostDisplay(origin: string): string {
  const trimmed = origin.trim()
  if (!trimmed) return ''
  try {
    const url = new URL(trimmed)
    if (url.protocol === 'https:' && url.port === String(DEFAULT_RECOMMENDATION_PORT)) {
      return url.hostname
    }
    return url.origin
  } catch {
    return trimmed
  }
}

function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer)
  let binary = ''
  const chunk = 0x8000
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk))
  }
  return btoa(binary)
}

export async function postRecommendationService<T = Record<string, unknown>>(
  hostOrigin: string,
  path: 'pair' | 'query' | 'transcribe' | 'voice-query' | 'feedback',
  options?: {
    signal?: AbortSignal
    language?: string
    currentTrackId?: string
    excludeTrackIds?: string[]
    body?: string | ArrayBuffer
  },
): Promise<T> {
  const url = new URL(hostOrigin.trim())
  if (url.protocol !== 'https:' || url.href !== url.origin + '/') {
    throw new Error('Enter the HTTPS origin of your Recommendation Engine (e.g. https://192.168.1.50:8443).')
  }

  const signal = options?.signal
  const language = options?.language
  const isVoicePath = path === 'transcribe' || path === 'voice-query'
  const currentTrack = path === 'voice-query' && options?.currentTrackId ? options.currentTrackId.trim() : ''
  const excludeTracks =
    path === 'voice-query' && options?.excludeTrackIds?.length
      ? JSON.stringify(options.excludeTrackIds.slice(0, 4096))
      : ''
  const body = options?.body
  const token = readRecommendationToken(url.origin)

  if (tauriBridge.isTauri()) {
    const res = await invoke<{ status: number; body: Record<string, unknown> }>('rec_proxy_request', {
      req: {
        host: url.origin,
        path,
        token: token || null,
        language: isVoicePath && language ? language : null,
        currentTrack: currentTrack || null,
        excludeTracks: excludeTracks || null,
        bodyJson: typeof body === 'string' ? body : null,
        bodyBase64: body instanceof ArrayBuffer ? arrayBufferToBase64(body) : null,
      },
    })
    signal?.throwIfAborted()
    if (res.status < 200 || res.status >= 300) {
      throw new Error(String(res.body?.error || `Recommendation Engine returned HTTP ${res.status}`))
    }
    return res.body as T
  }

  const response = await fetch(`${url.origin}/v1/${path}`, {
    method: 'POST',
    body,
    signal,
    credentials: 'omit',
    redirect: 'error',
    referrerPolicy: 'no-referrer',
    headers: {
      ...(isVoicePath && language ? { 'X-Language': language } : {}),
      ...(currentTrack ? { 'X-Current-Track': currentTrack } : {}),
      ...(excludeTracks ? { 'X-Exclude-Tracks': excludeTracks } : {}),
      ...(token ? { Authorization: `Bearer ${token}` } : {}),
      'Content-Type': typeof body === 'string' ? 'application/json' : 'application/octet-stream',
    },
  })
  const data = await response.json()
  if (!response.ok) {
    throw new Error(data.error || 'Check the Recommendation Engine connection.')
  }
  signal?.throwIfAborted()
  return data as T
}
