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

test('PWA Ask Cadence: 2-state flow, clean header, filter replacement, auto-play + Undo, and browse_results non-hijack', async ({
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

  let transcribeBytes = 0
  let transcribeMode: 'direct' | 'browse' = 'direct'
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
    if (req.url().endsWith('/v1/transcribe')) {
      const buf = req.postDataBuffer()
      transcribeBytes = buf ? buf.byteLength : 0
      const transcript =
        transcribeMode === 'direct' ? 'Play Variation 02' : 'latest Goldberg Variations'
      await route.fulfill({
        status: 200,
        headers: corsHeaders,
        body: JSON.stringify({ transcript }),
      })
      return
    }
    if (req.url().endsWith('/v1/query')) {
      if (transcribeMode === 'direct') {
        await route.fulfill({
          status: 200,
          headers: corsHeaders,
          body: JSON.stringify({
            library: stack.coreLibraryId,
            as_of: '2026-12-21',
            action: 'play_now',
            parse_kind: 'grounded_entity',
            resolution_mode: 'direct_track',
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
      } else {
        await route.fulfill({
          status: 200,
          headers: corsHeaders,
          body: JSON.stringify({
            library: stack.coreLibraryId,
            as_of: '2026-12-21',
            action: 'play_now',
            parse_kind: 'facets',
            resolution_mode: 'browse_results',
            confidence_tier: 'high',
            confidence_score: 0.96,
            parser: 'rules',
            interpretation: { mode: 'search', sort: 'latest' },
            results: [
              { id: 'trk_gb_2', title: 'Variation 01', album: 'Goldberg Variations', reasons: ['Latest'] },
              { id: 'trk_gb_3', title: 'Variation 02', album: 'Goldberg Variations', reasons: ['Latest'] },
            ],
            other_editions: [],
            alternatives: [],
          }),
        })
      }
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
    await expect(page.getByRole('button', { name: /Ask Cadence/i })).toHaveCount(0)

    await page.evaluate((origin) => {
      window.localStorage.setItem('cadence.recommendation.host.v1', origin)
      window.dispatchEvent(
        new CustomEvent('cadence:recommendation-host-changed', { detail: { origin } }),
      )
    }, MOCK_REC_ORIGIN)

    const askBtn = page.getByRole('button', { name: /Ask Cadence/i })
    await expect(askBtn).toBeVisible()
    expect(pairCount).toBeGreaterThanOrEqual(1)

    // Start Variation 01 (trk_gb_2) so Undo verification works cleanly.
    const mobileSearch = page.getByLabel('Search library')
    await mobileSearch.fill('Variation 01')
    await page.getByRole('button', { name: 'Play Variation 01', exact: true }).first().click()
    await expect.poll(() => fetchCoreCurrentTrackId(stack), { timeout: 15_000 }).toBe('trk_gb_2')
    await expect.poll(() => stack.rs130.getState().transportState, { timeout: 15_000 }).toBe('PLAYING')

    // 1. Direct single-song voice request: opens directly into Listening without clutter.
    await askBtn.click()
    await expect(page.getByText('Listening...')).toBeVisible()
    await expect(page.getByRole('button', { name: /Change IP/i })).toHaveCount(0)
    await expect(page.getByText(/Mixed speech/i)).toHaveCount(0)
    const finishBtn = page.getByRole('button', { name: 'Tap to finish' })
    await page.waitForTimeout(600)
    await finishBtn.click()

    await expect.poll(() => transcribeBytes, { timeout: 15_000 }).toBeGreaterThan(100)
    await expect.poll(() => fetchCoreCurrentTrackId(stack), { timeout: 15_000 }).toBe('trk_gb_3')
    await expect(mobileSearch).toHaveValue('Play Variation 02')
    const undoBtn = page.getByRole('button', { name: 'Undo' })
    await expect(undoBtn).toBeVisible()
    await undoBtn.click()
    await expect.poll(() => fetchCoreCurrentTrackId(stack), { timeout: 15_000 }).toBe('trk_gb_2')

    // 2. Browse multi-result voice request: replaces search filter without hijacking playback.
    transcribeMode = 'browse'
    await askBtn.click()
    await expect(page.getByText('Listening...')).toBeVisible()
    await page.waitForTimeout(600)
    await page.getByRole('button', { name: 'Tap to finish' }).click()

    await expect(mobileSearch).toHaveValue('latest Goldberg Variations')
    await expect(page.locator('body')).toContainText('Variation 01')
    await expect(page.locator('body')).toContainText('Variation 02')
    expect(await fetchCoreCurrentTrackId(stack)).toBe('trk_gb_2')
  } finally {
    await context.close()
    await stack.stop()
  }
})
