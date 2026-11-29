import { expect, test, vi } from 'vitest'
import { createEngineArtworkCache } from '../services/engineClient'

test('an invalidation prevents an older artwork response from repopulating the cache', async () => {
  let finish!: (value: { status: number; etag: string; contentType: string; base64: null; bytes: Uint8Array }) => void
  const response = new Promise<{ status: number; etag: string; contentType: string; base64: null; bytes: Uint8Array }>((resolve) => { finish = resolve })
  const cache = createEngineArtworkCache({ fetchArtwork: () => response })
  const create = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:old')
  const profile = { engineId: 'engine', baseUrl: 'http://localhost', pairingToken: 'token' }
  try {
    const pending = cache.getOrFetch(profile, 'release', 1)
    cache.invalidate('release')
    finish({ status: 200, etag: 'old', contentType: 'image/jpeg', base64: null, bytes: new Uint8Array([1]) })
    await pending
    expect(cache.getCached('engine', 'release', 1)).toBeNull()
  } finally {
    create.mockRestore()
    cache.clear()
  }
})

test('a late response for an older catalog revision cannot replace newer artwork', async () => {
  type Result = { status: number; etag: string; contentType: string; base64: null; bytes: Uint8Array }
  const completions: Array<(value: Result) => void> = []
  const cache = createEngineArtworkCache({ fetchArtwork: () => new Promise(resolve => completions.push(resolve)) })
  let sequence = 0
  const create = vi.spyOn(URL, 'createObjectURL').mockImplementation(() => `blob:${++sequence}`)
  const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {})
  const profile = { engineId: 'engine', baseUrl: 'http://localhost', pairingToken: 'token' }
  const result = (etag: string): Result => ({ status: 200, etag, contentType: 'image/jpeg', base64: null, bytes: new Uint8Array([1]) })
  try {
    const old = cache.getOrFetch(profile, 'release', 1)
    const fresh = cache.getOrFetch(profile, 'release', 2)
    completions[1](result('new'))
    expect(await fresh).toBe('blob:1')
    completions[0](result('old'))
    expect(await old).toBe('blob:1')
    expect(cache.getCached('engine', 'release', 2)).toBe('blob:1')
  } finally {
    cache.clear()
    create.mockRestore()
    revoke.mockRestore()
  }
})
