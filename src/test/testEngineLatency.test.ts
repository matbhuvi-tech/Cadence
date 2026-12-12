import { expect, test, vi } from 'vitest'
import { withHealthLatency } from '../services/coreControllerTransport'

test('records the elapsed time of an existing health probe', async () => {
  const now = vi.fn().mockReturnValueOnce(10).mockReturnValueOnce(52.6)
  const probe = vi.fn().mockResolvedValue({ ready: true })
  const result = await withHealthLatency(probe, now)({ baseUrl: 'https://engine' })
  expect(result).toEqual({ ready: true, latencyMs: 43 })
  expect(probe).toHaveBeenCalledTimes(1)
})

test('propagates health probe failures', async () => {
  const probe = vi.fn().mockRejectedValue(new Error('offline'))
  await expect(withHealthLatency(probe, () => 0)({ baseUrl: 'https://engine' })).rejects.toThrow('offline')
})
