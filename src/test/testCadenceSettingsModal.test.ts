import assert from 'node:assert/strict'
import { test  } from 'vitest'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { CadenceSettingsModal } from '../components/Modals/CadenceSettingsModal'
import { DEFAULT_PRIORITY_SETTINGS, evaluateCatalogProblems } from '../core/curatePriorities'

// Minimal browser globals for importing App / UI components in Node test runner.
if (typeof globalThis.window === 'undefined') {
  const storage = {
    getItem: () => null,
    setItem: () => {},
    removeItem: () => {},
    clear: () => {},
  }
  ;(globalThis as Record<string, unknown>).window = {
    addEventListener: () => {},
    removeEventListener: () => {},
    dispatchEvent: () => true,
    location: { href: 'http://localhost:5173', search: '', pathname: '/' },
    localStorage: storage,
    matchMedia: () => ({ matches: false, addListener: () => {}, removeListener: () => {} }),
    __TAURI_INTERNALS__: undefined,
  }
  ;(globalThis as Record<string, unknown>).document = {
    getElementById: () => ({ innerHTML: '', appendChild: () => {} }),
    createElement: () => ({ style: {}, setAttribute: () => {}, appendChild: () => {} }),
    addEventListener: () => {},
    removeEventListener: () => {},
    body: { style: {}, classList: { add: () => {}, remove: () => {} } },
  }
  ;(globalThis as Record<string, unknown>).localStorage = storage
}

const summary = evaluateCatalogProblems([], [], DEFAULT_PRIORITY_SETTINGS)

test('CadenceSettingsModal renders native dialog, tablist, and diagnostics panel cleanly', () => {
  const html = renderToStaticMarkup(
    createElement(CadenceSettingsModal, {
      isOpen: true,
      onClose: () => {},
      initialTab: 'diagnostics',
      prioritySettings: DEFAULT_PRIORITY_SETTINGS,
      prioritySummary: summary,
      onSavePrioritySettings: () => {},
    }),
  )

  assert.match(html, /<dialog\b[^>]*aria-labelledby=/)
  assert.doesNotMatch(html, /\brole="dialog"/)
  assert.doesNotMatch(html, /\baria-modal=/)
  assert.match(html, /role="tablist"/)
  assert.equal(html.match(/role="tab"/g)?.length, 5)
  assert.equal(html.match(/role="tabpanel"/g)?.length, 5)
  assert.match(html, /Playback Engine/)
  assert.match(html, /Recommendation Engine/)
  assert.match(html, /Debug Logging \(Idle Persistence\)/)
})

test('CadenceSettingsModal renders Playback Engine tab cleanly on This PC by default', () => {
  const html = renderToStaticMarkup(
    createElement(CadenceSettingsModal, {
      isOpen: true,
      onClose: () => {},
      initialTab: 'engine',
      prioritySettings: DEFAULT_PRIORITY_SETTINGS,
      prioritySummary: summary,
      onSavePrioritySettings: () => {},
    }),
  )

  assert.match(html, /This PC/)
  assert.match(html, /Connect to Cadence Core/)
})

test('CadenceSettingsModal renders Recommendation Engine tab with IP input and no query token', () => {
  const html = renderToStaticMarkup(
    createElement(CadenceSettingsModal, {
      isOpen: true,
      onClose: () => {},
      initialTab: 'recommendation',
      prioritySettings: DEFAULT_PRIORITY_SETTINGS,
      prioritySummary: summary,
      onSavePrioritySettings: () => {},
    }),
  )

  const recPanel = html.split(/role="tabpanel"[^>]*aria-labelledby="[^"]*-tab-recommendation"/)[1]?.split(/role="tabpanel"/)[0] ?? html
  assert.match(recPanel, /Recommendation Engine IP address/)
  assert.match(recPanel, /Save &amp; Test Connection/)
  assert.doesNotMatch(recPanel, /type="password"/i)
  assert.doesNotMatch(recPanel, /query token/i)
  assert.doesNotMatch(recPanel, /secure key/i)
})

test('CadenceSettingsModal renders Priority Settings tab with all 15 categories and Info · Exempt', () => {
  const html = renderToStaticMarkup(
    createElement(CadenceSettingsModal, {
      isOpen: true,
      onClose: () => {},
      initialTab: 'priorities',
      prioritySettings: DEFAULT_PRIORITY_SETTINGS,
      prioritySummary: summary,
      onSavePrioritySettings: () => {},
    }),
  )

  const priorityPanel = html.split(/role="tabpanel"[^>]*aria-labelledby="[^"]*-tab-priorities"/)[1] ?? html
  assert.equal(priorityPanel.match(/<select\b/g)?.length, Object.keys(DEFAULT_PRIORITY_SETTINGS).length)
  assert.match(html, /Info · Exempt/)
  assert.match(html, /Save priorities/)
})

test('CadenceSettingsModal renders Gemini API Key tab with key & model fields', () => {
  const html = renderToStaticMarkup(
    createElement(CadenceSettingsModal, {
      isOpen: true,
      onClose: () => {},
      initialTab: 'gemini',
      prioritySettings: DEFAULT_PRIORITY_SETTINGS,
      prioritySummary: summary,
      onSavePrioritySettings: () => {},
    }),
  )

  assert.match(html, /Gemini API key/)
  assert.match(html, /GEMINI_MODEL/)
  assert.match(html, /Remove saved key/)
})

test('AppContent renders always-visible Cadence Settings trigger without standalone floating Gemini button', async () => {
  const { AppContent } = await import('../App.tsx')
  const { AudioPlayerProvider } = await import('../context/AudioPlayerContext.tsx')
  const html = renderToStaticMarkup(
    createElement(AudioPlayerProvider, null, createElement(AppContent)),
  )
  assert.match(html, /aria-label="Open Cadence Settings"/)
  assert.doesNotMatch(html, /title="Gemini configuration"/)
})
