import { invoke } from '@tauri-apps/api/core'
import { tauriBridge } from './tauriBridge'

export interface LocalRecHardware {
  gpu: { present: boolean; name: string | null; vram_mib: number | null }
  ram_gib: number | null
  disk_free_gib: number | null
  wsl: { available: boolean; ubuntu_installed: boolean; essentia_ready: boolean }
  ollama: { installed: boolean; running: boolean; models: string[]; url: string; backend?: 'ollama' | 'openai' }
  python?: string
}

export interface LocalRecPackJob {
  state: 'idle' | 'running' | 'installed' | 'failed' | 'action_required'
  progress: string
  error: string | null
  logs: string[]
  updated_at?: number
}

export interface LocalRecPack {
  id: 'core' | 'whisper_cuda' | 'ollama_qwen' | 'acoustic_gpu' | 'essentia_wsl'
  title: string
  description: string
  size_hint: string
  installed: boolean
  enabled: boolean
  can_install: boolean
  requirements: string
  job: LocalRecPackJob
}

export interface LocalRecStatus {
  engine_url: string
  ingest_token: string
  config: {
    host?: string
    port?: number
    setup_port?: number
    mask?: number
    origins?: string[]
    audio_stage_quota_mib?: number
    model?: string | null
    device?: string
    music_context?: boolean
    llm_model?: string | null
    llm_url?: string
    audio_worker_enabled?: boolean
  }
  hardware: LocalRecHardware
  packs: LocalRecPack[]
  log_tail: string
}

interface RecSetupResponse {
  status: number
  body: Record<string, unknown>
  text?: string | null
}

async function callRecSetup(
  method: 'GET' | 'POST',
  path: string,
  body?: Record<string, unknown>,
): Promise<RecSetupResponse> {
  return invoke<RecSetupResponse>('rec_setup_request', {
    req: {
      method,
      path,
      bodyJson: body ? JSON.stringify(body) : null,
    },
  })
}

export async function fetchLocalRecommendationStatus(
  refresh = false,
): Promise<LocalRecStatus | null> {
  if (!tauriBridge.isTauri()) return null
  try {
    const res = await callRecSetup('GET', refresh ? '/api/status?refresh=1' : '/api/status')
    if (res.status < 200 || res.status >= 300) return null
    return res.body as unknown as LocalRecStatus
  } catch {
    return null
  }
}

export async function updateLocalRecommendationConfig(patch: {
  origins?: string[]
  mask?: string
  audio_stage_quota_mib?: number
  llm_url?: string
  llm_model?: string | null
}): Promise<void> {
  const res = await callRecSetup('POST', '/api/config', patch)
  if (res.status < 200 || res.status >= 300) {
    throw new Error(String(res.body?.error || `Failed saving config (HTTP ${res.status})`))
  }
}

export async function rotateLocalRecommendationToken(): Promise<string> {
  const res = await callRecSetup('POST', '/api/token/rotate')
  if (res.status < 200 || res.status >= 300) {
    throw new Error(String(res.body?.error || `Failed rotating token (HTTP ${res.status})`))
  }
  return String(res.body?.ingest_token || '')
}

export async function fetchLocalRecommendationCert(): Promise<string> {
  const res = await callRecSetup('GET', '/api/cert')
  if (res.status < 200 || res.status >= 300 || !res.text) {
    throw new Error(String(res.body?.error || `Failed fetching certificate (HTTP ${res.status})`))
  }
  return res.text
}

export async function installLocalRecommendationAddon(
  packId: LocalRecPack['id'],
): Promise<void> {
  const res = await callRecSetup('POST', `/api/addons/${packId}/install`)
  if (res.status < 200 || res.status >= 300) {
    throw new Error(String(res.body?.error || `Failed starting setup for ${packId}`))
  }
}

export async function restartLocalRecommendationEngine(): Promise<void> {
  const res = await callRecSetup('POST', '/api/restart')
  if (res.status < 200 || res.status >= 300) {
    throw new Error(String(res.body?.error || `Failed restarting engine (HTTP ${res.status})`))
  }
}
