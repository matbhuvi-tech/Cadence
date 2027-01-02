import { afterEach, describe, expect, test, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { LocalRecommendationManager } from './LocalRecommendationManager'
import * as setupService from '../../services/recommendationSetupService'

const sampleStatus: setupService.LocalRecStatus = {
  engine_url: 'https://192.168.1.50:8443',
  ingest_token: 'tok-secret-123456',
  config: {
    mask: 0xf0,
    origins: ['https://localhost', 'https://192.168.1.10:4040'],
    audio_stage_quota_mib: 4096,
  },
  hardware: {
    gpu: { present: true, name: 'NVIDIA GeForce RTX 4070', vram_mib: 12288 },
    ram_gib: 32,
    disk_free_gib: 240,
    wsl: { available: true, ubuntu_installed: true, essentia_ready: true },
    ollama: { installed: true, running: true, models: ['qwen2.5:7b'], url: 'http://127.0.0.1:11434' },
  },
  packs: [
    {
      id: 'core',
      title: 'Core Search, Sync & More-Like-This',
      description: 'Bundled core engine.',
      size_hint: 'Bundled',
      installed: true,
      enabled: true,
      can_install: false,
      requirements: 'None',
      job: { state: 'idle', progress: '', error: null, logs: [] },
    },
    {
      id: 'whisper_cuda',
      title: 'Voice Search (Whisper large-v3 + CUDA)',
      description: 'On-device speech recognition.',
      size_hint: '~4.5 GB download',
      installed: false,
      enabled: false,
      can_install: true,
      requirements: 'NVIDIA GPU',
      job: { state: 'idle', progress: '', error: null, logs: [] },
    },
    {
      id: 'ollama_qwen',
      title: 'Natural Language Understanding (Ollama + Qwen 7B)',
      description: 'Local query parser.',
      size_hint: '~4.7 GB model',
      installed: true,
      enabled: true,
      can_install: true,
      requirements: 'Ollama',
      job: { state: 'idle', progress: '', error: null, logs: [] },
    },
    {
      id: 'acoustic_gpu',
      title: 'Acoustic Similarity Worker (MERT + CLAP)',
      description: 'Audio embeddings.',
      size_hint: '~3.8 GB download',
      installed: false,
      enabled: false,
      can_install: true,
      requirements: 'NVIDIA GPU',
      job: { state: 'idle', progress: '', error: null, logs: [] },
    },
    {
      id: 'essentia_wsl',
      title: 'Vocal & Passage Analysis (Essentia via WSL2)',
      description: 'Passage analysis.',
      size_hint: '~1.2 GB inside WSL2',
      installed: false,
      enabled: false,
      can_install: true,
      requirements: 'WSL2 Ubuntu-24.04',
      job: { state: 'idle', progress: '', error: null, logs: [] },
    },
  ],
  log_tail: '[server] HTTPS listening on https://192.168.1.50:8443',
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('LocalRecommendationManager', () => {
  test('does not fetch status when inactive', () => {
    const spy = vi.spyOn(setupService, 'fetchLocalRecommendationStatus').mockResolvedValue(sampleStatus)
    render(<LocalRecommendationManager active={false} />)
    expect(spy).not.toHaveBeenCalled()
  })

  test('shows unavailable notice and Retry when local setup service is unreachable', async () => {
    const spy = vi.spyOn(setupService, 'fetchLocalRecommendationStatus').mockResolvedValue(null)
    render(<LocalRecommendationManager active={true} />)
    await waitFor(() =>
      expect(screen.getByText(/Local Recommendation Engine not detected on this PC/)).toBeTruthy(),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    expect(spy).toHaveBeenCalledTimes(2)
  })

  test('renders pairing controls, hardware readiness, all 5 AI packs, and actions', async () => {
    vi.spyOn(setupService, 'fetchLocalRecommendationStatus').mockResolvedValue(sampleStatus)
    const installSpy = vi.spyOn(setupService, 'installLocalRecommendationAddon').mockResolvedValue()
    const rotateSpy = vi.spyOn(setupService, 'rotateLocalRecommendationToken').mockResolvedValue('tok-new-999')
    const configSpy = vi.spyOn(setupService, 'updateLocalRecommendationConfig').mockResolvedValue()
    const restartSpy = vi.spyOn(setupService, 'restartLocalRecommendationEngine').mockResolvedValue()
    const onUse = vi.fn()

    render(<LocalRecommendationManager active={true} onUseEngineAddress={onUse} />)

    await waitFor(() => expect(screen.getByText('https://192.168.1.50:8443')).toBeTruthy())
    expect(screen.getByText('NVIDIA GeForce RTX 4070 (12 GB)')).toBeTruthy()
    expect(screen.getByText('Core Search, Sync & More-Like-This')).toBeTruthy()
    expect(screen.getByText('Voice Search (Whisper large-v3 + CUDA)')).toBeTruthy()
    expect(screen.getByText('Natural Language Understanding (Ollama + Qwen 7B)')).toBeTruthy()
    expect(screen.getByText('Acoustic Similarity Worker (MERT + CLAP)')).toBeTruthy()
    expect(screen.getByText('Vocal & Passage Analysis (Essentia via WSL2)')).toBeTruthy()

    // Token is masked until shown
    expect(screen.queryByText('tok-secret-123456')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Show Token' }))
    expect(screen.getByText('tok-secret-123456')).toBeTruthy()

    // Use This PC passes engine URL to parent
    fireEvent.click(screen.getByRole('button', { name: 'Use This PC' }))
    expect(onUse).toHaveBeenCalledWith('https://192.168.1.50:8443')

    // Rotate token triggers IPC
    fireEvent.click(screen.getByRole('button', { name: 'Rotate Token' }))
    await waitFor(() => expect(rotateSpy).toHaveBeenCalledTimes(1))

    // Origins save triggers config update + restart
    fireEvent.click(screen.getByRole('button', { name: 'Save & Restart' }))
    await waitFor(() =>
      expect(configSpy).toHaveBeenCalledWith({
        origins: ['https://localhost', 'https://192.168.1.10:4040'],
      }),
    )
    expect(restartSpy).toHaveBeenCalled()

    // Clicking Install on Whisper triggers addon install
    const installButtons = screen.getAllByRole('button', { name: 'Install' })
    fireEvent.click(installButtons[0])
    await waitFor(() => expect(installSpy).toHaveBeenCalledWith('whisper_cuda'))
  })

  test('displays Local LLM (OpenAI) label and saves endpoint and model in Advanced Settings', async () => {
    vi.spyOn(setupService, 'fetchLocalRecommendationStatus').mockResolvedValue({
      ...sampleStatus,
      config: {
        ...sampleStatus.config,
        llm_url: 'http://127.0.0.1:47831/v1',
        llm_model: 'qwen4-35b-a3b-gsq-rco-iq3_s',
      },
      hardware: {
        ...sampleStatus.hardware,
        ollama: {
          installed: true,
          running: true,
          models: ['qwen4-35b-a3b-gsq-rco-iq3_s'],
          url: 'http://127.0.0.1:47831/v1',
          backend: 'openai',
        },
      },
    })
    const configSpy = vi.spyOn(setupService, 'updateLocalRecommendationConfig').mockResolvedValue()
    vi.spyOn(setupService, 'restartLocalRecommendationEngine').mockResolvedValue()

    render(<LocalRecommendationManager active={true} />)

    await waitFor(() => expect(screen.getByText('Local LLM (OpenAI)')).toBeTruthy())
    expect(screen.getByLabelText('Local LLM Endpoint')).toHaveProperty('value', 'http://127.0.0.1:47831/v1')
    expect(screen.getByLabelText('Local LLM Model')).toHaveProperty('value', 'qwen4-35b-a3b-gsq-rco-iq3_s')

    fireEvent.click(screen.getByRole('button', { name: 'Save Advanced & Restart' }))
    await waitFor(() =>
      expect(configSpy).toHaveBeenCalledWith({
        audio_stage_quota_mib: 4096,
        mask: '0xf0',
        llm_url: 'http://127.0.0.1:47831/v1',
        llm_model: 'qwen4-35b-a3b-gsq-rco-iq3_s',
      }),
    )
  })
})
