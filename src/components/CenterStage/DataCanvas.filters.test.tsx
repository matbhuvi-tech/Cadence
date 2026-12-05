import React, { useState } from 'react'
import { render, screen, fireEvent } from '@testing-library/react'
import { expect, test, vi } from 'vitest'
import { DataCanvas } from './DataCanvas'
import type { FacetSelections } from '../LeftRail/FacetedFilters'

vi.mock('./AlbumCoverGrid', () => ({ AlbumCoverGrid: () => <div>Album grid</div> }))
vi.mock('../../hooks/useContainerBreakpoint', () => ({ useContainerBreakpoint: () => ({ containerRef: { current: null }, tier: 'wide', isUltrawide: false }) }))

function Harness({ initialFacets = {}, initialSearch = "" }: { initialFacets?: FacetSelections, initialSearch?: string }) {
  const [facets, setFacets] = useState<FacetSelections>(initialFacets)
  const [search, setSearch] = useState(initialSearch)
  return <DataCanvas viewMode="cover_grid" onViewModeChange={() => {}} searchQuery={search} onSearchChange={setSearch}
    works={[]} releases={[]} tracks={[]} totalLibraryTracksCount={1} facets={facets} onFacetChange={setFacets}
    onSelectTrack={() => {}} selectedTrackIds={new Set()} onToggleTrackSelection={() => {}} onSelectAllTracks={() => {}}
    onSelectVariant={() => {}} onInspectRelease={() => {}} onOpenSidecar={() => {}} onApplyBatchEdits={() => {}} onOpenImportModal={() => {}} />
}

test('draft filters apply together and dismissal discards changes', () => {
  render(<Harness />)
  const trigger = screen.getByRole('button', { name: /^filters$/i })
  fireEvent.click(trigger)
  fireEvent.click(screen.getByRole('button', { name: '2010s' }))
  expect(screen.queryByTitle('Remove Era filter')).toBeNull()
  fireEvent.click(screen.getByRole('button', { name: /show results/i }))
  expect(screen.getByTitle('Remove Era filter')).toBeTruthy()
  expect(document.activeElement).toBe(trigger)
  fireEvent.click(trigger)
  fireEvent.click(screen.getByRole('button', { name: '2000s' }))
  fireEvent.keyDown(window, { key: 'Escape' })
  expect(screen.getByText('2010s')).toBeTruthy()
  fireEvent.click(trigger)
  expect(screen.getByRole('button', { name: '2010s' }).getAttribute('aria-pressed')).toBe('true')
  fireEvent.click(screen.getByRole('button', { name: /cancel/i }))
  fireEvent.click(screen.getByTitle('Remove Era filter'))
  expect(screen.queryByTitle('Remove Era filter')).toBeNull()
})


test('clear filters preserves search and cancellation keeps applied selections', () => {
  render(<Harness initialFacets={{ era: '2010s', language: 'Tamil' }} initialSearch="duet" />)
  fireEvent.click(screen.getByRole('button', { name: /^filters$/i }))
  fireEvent.click(screen.getByRole('button', { name: '2000s' }))
  fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
  expect(screen.getByTitle('Remove Era filter')).toBeTruthy()
  expect(screen.getByText('2010s')).toBeTruthy()
  fireEvent.click(screen.getByRole('button', { name: 'Clear filters' }))
  expect(screen.queryByTitle('Remove Era filter')).toBeNull()
  expect(screen.queryByTitle('Remove Language filter')).toBeNull()
  expect((screen.getByPlaceholderText(/filter in-place/i) as HTMLInputElement).value).toBe('duet')
})

