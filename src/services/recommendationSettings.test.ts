import { beforeEach, describe, expect, it, vi } from 'vitest'

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invoke(...args) }))
vi.mock('./tauriBridge', () => ({ tauriBridge: { isTauri: () => true } }))

import { postRecommendationService, readRecommendationToken, writeRecommendationHost } from './recommendationSettings'

describe('Recommendation Engine credentials', () => {
  beforeEach(() => {
    window.localStorage.clear()
    invoke.mockReset()
    invoke.mockResolvedValue({ status: 200, body: { library: 'lib' } })
  })

  it('passes credentials to the native proxy only for the configured origin', async () => {
    const origin = writeRecommendationHost('192.168.1.50', 'secret')
    await postRecommendationService(origin, 'pair')
    expect(invoke).toHaveBeenLastCalledWith('rec_proxy_request', expect.objectContaining({ req: expect.objectContaining({ token: 'secret' }) }))
    await postRecommendationService('https://192.168.1.51:8443', 'pair')
    expect(invoke).toHaveBeenLastCalledWith('rec_proxy_request', expect.objectContaining({ req: expect.objectContaining({ token: null }) }))
    writeRecommendationHost('192.168.1.51')
    expect(readRecommendationToken(origin)).toBe('')
  })

  it('retains a saved token when the same host is saved without a replacement', () => {
    const origin = writeRecommendationHost('192.168.1.50', 'secret')
    writeRecommendationHost(origin)
    expect(readRecommendationToken(origin)).toBe('secret')
    writeRecommendationHost('')
    expect(readRecommendationToken(origin)).toBe('')
  })
})
