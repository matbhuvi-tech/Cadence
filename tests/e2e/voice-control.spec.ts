import { expect, test } from '@playwright/test'
import { startCadenceStack, type CadenceE2eStack } from './fixtures/cadenceHarness'

const MOCK_REC_ORIGIN = 'https://127.0.0.1:18443'

test.use({
  launchOptions: {
    args: [
      '--use-fake-ui-for-media-stream',
      '--use-fake-device-for-media-stream',
    ],
  },
  permissions: ['microphone'],
})

async function fetchCoreCurrentTrackId(stack: CadenceE2eStack): Promise<string | undefined> {
  const res = await fetch(`${stack.coreUrl}/v1/core`, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'x-cadence-token': stack.pairingToken,
    },
    body: JSON.stringify({
      protocolVersion: 1,
      engineId: stack.coreEngineId,
      libraryId: stack.coreLibraryId,
      operation: 'session.snapshot',
    }),
  })
  const body = (await res.json()) as {
    data?: {
      playback?: { trackId?: string; track?: { id?: string } }
      queue?: {
        currentEntryId?: string
        entries?: Array<{ entryId?: string; id?: string; trackId: string }>
      }
    }
  }
  const currentEntry = body.data?.queue?.entries?.find(
    (e) => (e.entryId ?? e.id) === body.data?.queue?.currentEntryId,
  )
  return body.data?.playback?.trackId ?? body.data?.playback?.track?.id ?? currentEntry?.trackId
}

test('PWA voice control: gated on rec engine, Hold-to-Talk -> /v1/voice-query -> immediate auto-play + Undo toast', async ({
  browser,
}) => {
  const stack = await startCadenceStack()
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
    permissions: ['microphone'],
  })
  const page = await context.newPage()

  let voiceQueryBytes = 0
  let voiceQueryContentType = ''
  let pairCount = 0

  await context.route(`${MOCK_REC_ORIGIN}/v1/**`, async (route) => {
    const req = route.request()
    const origin = req.headers()['origin'] || '*'
    const corsHeaders = {
      'Access-Control-Allow-Origin': origin,
      'Access-Control-Allow-Methods': 'POST, OPTIONS',
      'Access-Control-Allow-Headers':
        'Authorization, Content-Type, X-Language, X-Current-Track, X-Exclude-Tracks',
      'Content-Type': 'application/json',
    }
    if (req.method() === 'OPTIONS') {
      await route.fulfill({ status: 200, headers: corsHeaders, body: '{}' })
      return
    }
    if (req.url().endsWith('/v1/pair')) {
      pairCount += 1
      await route.fulfill({
        status: 200,
        headers: corsHeaders,
        body: JSON.stringify({ library: stack.coreLibraryId, voice: true, llm: true }),
      })
      return
    }
    if (req.url().endsWith('/v1/voice-query')) {
      const buf = req.postDataBuffer()
      voiceQueryBytes = buf ? buf.byteLength : 0
      voiceQueryContentType = req.headers()['content-type'] || ''
      await route.fulfill({
        status: 200,
        headers: corsHeaders,
        body: JSON.stringify({
          library: stack.coreLibraryId,
          as_of: '2026-12-21',
          transcript: 'Play Variation 02',
          action: 'play_now',
          parse_kind: 'grounded_entity',
          confidence_tier: 'high',
          confidence_score: 0.95,
          parser: 'rules',
          interpretation: { mode: 'search', title: 'Variation 02' },
          results: [
            {
              id: 'trk_gb_3',
              title: 'Variation 02',
              album: 'Goldberg Variations',
              edition_badge: 'DSD64',
              reasons: ['title: Variation 02', 'DSD64'],
            },
          ],
          other_editions: [],
          alternatives: [],
        }),
      })
      return
    }
    await route.fulfill({ status: 404, headers: corsHeaders, body: '{"error":"not found"}' })
  })

  try {
    await page.goto(stack.pwaUrl)
    await page.getByRole('button', { name: /Cadence Core/i }).click()
    await page.getByRole('button', { name: /HTTP \(Local LAN\)/i }).click()
    await page.locator('input[placeholder*="192.168"]').fill('127.0.0.1')
    await page.locator('input[type="number"]').fill(String(stack.corePort))
    await page
      .locator('input[placeholder*="Optional for Cadence Engine"], input[placeholder*="4829"]')
      .fill(stack.pairingToken)
    await page.locator('button[type="submit"]').filter({ hasText: /Connect/i }).click()
    await expect(page.locator('body')).toContainText('ROSE-RS130')

    // Gating: without a paired Recommendation Engine, the voice mic button is NOT shown.
    await expect(page.getByRole('button', { name: /Ask for music/i })).toHaveCount(0)

    // Configure Recommendation Engine origin and fire the event-driven host change event.
    await page.evaluate((origin) => {
      window.localStorage.setItem('cadence.recommendation.host.v1', origin)
      window.dispatchEvent(
        new CustomEvent('cadence:recommendation-host-changed', { detail: { origin } }),
      )
    }, MOCK_REC_ORIGIN)

    // Voice button becomes visible once paired.
    const askBtn = page.getByRole('button', { name: /Ask for music/i })
    await expect(askBtn).toBeVisible()
    expect(pairCount).toBeGreaterThanOrEqual(1)

    // Start Variation 01 (trk_gb_2) through the PWA so coreSnapshot.revision is current,
    // enabling Undo verification after immediate voice auto-play interrupts it.
    const mobileSearch = page.getByLabel('Search library')
    await mobileSearch.fill('Variation 01')
    await page.getByRole('button', { name: 'Play Variation 01', exact: true }).first().click()
    await expect.poll(() => fetchCoreCurrentTrackId(stack), { timeout: 15_000 }).toBe('trk_gb_2')
    await expect.poll(() => stack.rs130.getState().transportState, { timeout: 15_000 }).toBe('PLAYING')
    await expect(page.getByRole('button', { name: 'Expand Now Playing' })).toBeVisible()
    await mobileSearch.clear()

    // Open voice request sheet and perform a Hold-to-Talk gesture (>= 350ms).
    await askBtn.click()
    const micBtn = page.getByRole('button', { name: 'Hold to talk' })
    await expect(micBtn).toBeVisible()

    const box = await micBtn.boundingBox()
    expect(box).not.toBeNull()
    await page.mouse.move(box!.x + box!.width / 2, box!.y + box!.height / 2)
    await page.mouse.down()
    await page.waitForTimeout(650)
    await page.mouse.up()

    // Verify binary PCM audio reached single-round-trip /v1/voice-query
    await expect.poll(() => voiceQueryBytes, { timeout: 15_000 }).toBeGreaterThan(100)
    expect(voiceQueryContentType).toContain('application/octet-stream')

    // Verify immediate auto-play on cadence-headless + reversible Undo / Not this? toast
    await expect
      .poll(() => fetchCoreCurrentTrackId(stack), { timeout: 15_000 })
      .toBe('trk_gb_3')
    await expect(page.locator('body')).toContainText('Playing Variation 02')
    const undoBtn = page.getByRole('button', { name: 'Undo' })
    await expect(undoBtn).toBeVisible()
    await expect(page.getByRole('button', { name: 'Not this?' })).toBeVisible()

    // Clicking Undo restores the previously playing track (trk_gb_2)
    await undoBtn.click()
    await expect
      .poll(() => fetchCoreCurrentTrackId(stack), { timeout: 15_000 })
      .toBe('trk_gb_2')
  } finally {
    await context.close()
    await stack.stop()
  }
})
