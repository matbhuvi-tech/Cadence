// Isolated desktop journey smoke test. No live library, remote services or file writes.
import { build } from 'vite'
import tailwind from '@tailwindcss/vite'
import { chromium } from 'playwright'
import assert from 'node:assert/strict'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const { output } = await build({
  configFile: false,
  logLevel: 'error',
  plugins: [
    tailwind(),
    {
      name: 'journey-fixture',
      resolveId(id) {
        if (id === 'journey-fixture') return join(process.cwd(), 'journey-fixture.tsx')
      },
      load(id) {
        if (id.endsWith('journey-fixture.tsx'))
          return [
            "import React from 'react'",
            "import {createRoot} from 'react-dom/client'",
            "import './src/index.css'",
            "import {reviewFixture} from './src/test/enrichmentReviewFixture'",
            "import {UnifiedCurateCockpit} from './src/components/Curate/UnifiedCurateCockpit'",
            'const {releases,tracks,raw}=reviewFixture()',
            "createRoot(document.querySelector('#root')).render(React.createElement(UnifiedCurateCockpit,{albumFirst:true,releases,tracks,rawTracks:raw,onBackToLibrary:()=>{},showToast:()=>{}}))",
          ].join(';')
      },
    },
  ],
  build: {
    write: false,
    minify: false,
    rollupOptions: { input: 'journey-fixture', output: { entryFileNames: 'journey.js' } },
  },
})
let browser
try {
  browser = await chromium.launch()
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } })
  page.setDefaultTimeout(10000)
  const origin = 'http://fixture.local/'
  const errors = []
  page.on('pageerror', (e) => {
    errors.push(e.message)
    console.error(e.message)
  })
  await page.route('**/*', (route) => {
    const url = route.request().url()
    if (url === origin)
      return route.fulfill({ contentType: 'text/html', body: '<div id="root" style="height:100vh"></div>' })
    const asset = output.find((a) => origin + a.fileName === url)
    return asset ? route.fulfill({ contentType: 'text/javascript', body: asset.code }) : route.abort()
  })
  await page.goto(origin)
  for (const css of output.filter((a) => a.fileName.endsWith('.css')))
    await page.addStyleTag({ content: css.source })
  await page.addScriptTag({ type: 'module', url: origin + 'journey.js' })
  const click = (name) => page.getByRole('button', { name, exact: true }).click()
  await page.getByRole('searchbox').waitFor()
  await page.screenshot({ path: join(tmpdir(), 'cadence-journey-home.png') })
  const start = performance.now()
  await page.getByRole('searchbox').fill('Overture')
  await page.getByText('Fixture 00', { exact: true }).click()
  await page.getByText('Album source', { exact: true }).waitFor()
  console.log('Search to album (ms)', Math.round(performance.now() - start))
  await page.screenshot({ path: join(tmpdir(), 'cadence-journey-album.png') })
  await click('Find another match')
  await page.getByLabel('Album link').waitFor()
  await click('Close search')
  await click('Track artist r0-0')
  await page.getByLabel('Edit Track artist', { exact: true }).fill('Guest')
  await click('Apply')
  await page.screenshot({ path: join(tmpdir(), 'cadence-album-review.png') })
  await click('Review changes')
  assert.equal(await page.getByRole('button', { name: 'Save in Cadence' }).isDisabled(), true)
  await click('Back to editing')
  await click('Review later')
  await page.getByText('Fixture 00', { exact: true }).waitFor()
  assert.equal(await page.getByRole('searchbox').inputValue(), 'Overture')
  assert.deepEqual(errors, [])
} finally {
  await browser?.close()
}
