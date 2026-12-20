import { act, fireEvent, render, screen } from '@testing-library/react'
import { expect, test, vi } from 'vitest'
import type { EngineClient } from '../../services/engineClient'
import { AutoEnrichmentInspectorCard } from './AutoEnrichmentPanel'

const detail = (releaseId: string) => ({
  releaseId, status: 'needs_review', overlays: [], tracks: [], userActions: [], vetoes: [],
})

test('R3 an old album action cannot reload the previous detail after navigation', async () => {
  let finish!: () => void
  const pending = new Promise<void>(resolve => { finish = resolve })
  const getEnrichmentAlbumDetail = vi.fn(async (id: string) => detail(id))
  const engineClient = { getEnrichmentAlbumDetail, applyEnrichmentAlbumAction: () => pending } as unknown as EngineClient
  const onCatalogMutated = vi.fn()
  const props = { engineClient, onCatalogMutated, showToast: vi.fn(), refreshNonce: 0 }
  const { rerender } = render(<AutoEnrichmentInspectorCard {...props} albumId="a" />)
  fireEvent.click(await screen.findByText('Keep Original'))
  rerender(<AutoEnrichmentInspectorCard {...props} albumId="b" />)
  await act(async () => { finish(); await pending })
  expect(getEnrichmentAlbumDetail.mock.calls).toEqual([['a'], ['b']])
  expect(onCatalogMutated).not.toHaveBeenCalled()
})

test('R3 suppresses inspector reads while busy and discards superseded responses', async () => {
  let finish!: (value: ReturnType<typeof detail>) => void
  const pending = new Promise<ReturnType<typeof detail>>(resolve => { finish = resolve })
  const read = vi.fn().mockReturnValueOnce(pending).mockResolvedValueOnce(detail('wrong-release'))
  const props = {
    engineClient: { getEnrichmentAlbumDetail: read } as unknown as EngineClient,
    onCatalogMutated: vi.fn(), onDetailChange: vi.fn(), showToast: vi.fn(), refreshNonce: 0,
  }
  const { rerender } = render(<AutoEnrichmentInspectorCard {...props} albumId="a" />)
  rerender(<AutoEnrichmentInspectorCard {...props} albumId="b" transportBusy />)
  await act(async () => { finish(detail('a')); await pending })
  expect(read).toHaveBeenCalledTimes(1)
  await act(async () => rerender(<AutoEnrichmentInspectorCard {...props} albumId="b" />))
  expect(read).toHaveBeenCalledTimes(2)
  expect(props.onDetailChange.mock.calls.every(([value]) => value === null)).toBe(true)
})
