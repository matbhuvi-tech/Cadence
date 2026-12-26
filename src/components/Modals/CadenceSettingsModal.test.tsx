import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { CadenceSettingsModal } from './CadenceSettingsModal'
import { DEFAULT_PRIORITY_SETTINGS, evaluateCatalogProblems } from '../../core/curatePriorities'

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn().mockResolvedValue(true),
}))

const emptySummary = evaluateCatalogProblems([], [], DEFAULT_PRIORITY_SETTINGS)

describe('CadenceSettingsModal', () => {
  it('opens on initialTab and switches tabs via click and keyboard navigation', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()

    render(
      <CadenceSettingsModal
        isOpen
        onClose={onClose}
        initialTab="diagnostics"
        prioritySettings={DEFAULT_PRIORITY_SETTINGS}
        prioritySummary={emptySummary}
        onSavePrioritySettings={vi.fn()}
      />,
    )

    const tablist = screen.getByRole('tablist', { name: 'Cadence Settings sections' })
    const tabs = within(tablist).getAllByRole('tab')
    expect(tabs).toHaveLength(5)
    expect(tabs[0]).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByText(/Debug Logging \(Idle Persistence\)/i)).toBeVisible()

    // Click to switch to Priority Settings tab
    await user.click(screen.getByRole('tab', { name: /Priority Settings/i }))
    expect(screen.getByRole('tab', { name: /Priority Settings/i })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('button', { name: /Save priorities/i })).toBeVisible()

    // Keyboard navigation: ArrowRight -> Gemini, Home -> Diagnostics, End -> Gemini
    await user.keyboard('{ArrowRight}')
    expect(screen.getByRole('tab', { name: /Gemini API Key/i })).toHaveAttribute('aria-selected', 'true')

    await user.keyboard('{Home}')
    expect(screen.getByRole('tab', { name: /Diagnostics & Debug Logs/i })).toHaveAttribute('aria-selected', 'true')

    await user.keyboard('{End}')
    expect(screen.getByRole('tab', { name: /Gemini API Key/i })).toHaveAttribute('aria-selected', 'true')

    // Close button invokes onClose
    await user.click(screen.getByRole('button', { name: 'Close Cadence Settings' }))
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('allows changing a priority category and saving updated priority settings', async () => {
    const user = userEvent.setup()
    const onSavePrioritySettings = vi.fn()

    render(
      <CadenceSettingsModal
        isOpen
        onClose={vi.fn()}
        initialTab="priorities"
        prioritySettings={DEFAULT_PRIORITY_SETTINGS}
        prioritySummary={emptySummary}
        onSavePrioritySettings={onSavePrioritySettings}
      />,
    )

    const selects = screen.getAllByRole('combobox')
    expect(selects).toHaveLength(Object.keys(DEFAULT_PRIORITY_SETTINGS).length)

    const firstSelect = selects[0] as HTMLSelectElement
    const nextValue = firstSelect.value === 'P0' ? 'P1' : 'P0'
    await user.selectOptions(firstSelect, nextValue)
    expect(firstSelect.value).toBe(nextValue)

    await user.click(screen.getByRole('button', { name: /Save priorities/i }))
    expect(onSavePrioritySettings).toHaveBeenCalledTimes(1)
    expect(onSavePrioritySettings).toHaveBeenCalledWith(expect.any(Object))
  })

  it('saves Recommendation Engine IP address and tests connection without any token', async () => {
    window.localStorage.clear()
    const user = userEvent.setup()
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ library: 'lib-tamil', voice: true }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      }),
    )

    render(
      <CadenceSettingsModal
        isOpen
        onClose={vi.fn()}
        initialTab="recommendation"
        prioritySettings={DEFAULT_PRIORITY_SETTINGS}
        prioritySummary={emptySummary}
        onSavePrioritySettings={vi.fn()}
      />,
    )

    expect(screen.getByLabelText(/Recommendation Engine query token/i)).toBeInTheDocument()
    const ipInput = screen.getByRole('textbox', { name: /Recommendation Engine IP address/i })
    await user.type(ipInput, '192.168.1.50')
    await user.click(screen.getByRole('button', { name: /Save & Test Connection/i }))

    expect(window.localStorage.getItem('cadence.recommendation.host.v1')).toBe('https://192.168.1.50:8443')
    expect(fetchSpy).toHaveBeenCalledWith(
      'https://192.168.1.50:8443/v1/pair',
      expect.objectContaining({
        method: 'POST',
      }),
    )
    const fetchInit = fetchSpy.mock.calls[0]?.[1] as RequestInit
    const headers = (fetchInit.headers ?? {}) as Record<string, string>
    expect(headers.Authorization).toBeUndefined()
    expect(await screen.findByText(/Connected · Library: lib-tamil/i)).toBeVisible()

    fetchSpy.mockRestore()
  })

  it('sends the query token when pairing with its configured engine', async () => {
    window.localStorage.clear()
    const user = userEvent.setup()
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response(JSON.stringify({ library: 'lib' }), { status: 200 }))
    render(<CadenceSettingsModal isOpen onClose={vi.fn()} initialTab="recommendation" prioritySettings={DEFAULT_PRIORITY_SETTINGS} prioritySummary={emptySummary} onSavePrioritySettings={vi.fn()} />)
    await user.type(screen.getByRole('textbox', { name: /Recommendation Engine IP address/i }), '192.168.1.50')
    await user.type(screen.getByLabelText(/Recommendation Engine query token/i), 'test-token')
    await user.click(screen.getByRole('button', { name: /Save & Test Connection/i }))
    expect((fetchSpy.mock.calls[0][1]?.headers as Record<string, string>).Authorization).toBe('Bearer test-token')
    fetchSpy.mockRestore()
  })
})
