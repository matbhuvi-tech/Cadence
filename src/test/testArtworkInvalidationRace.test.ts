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
