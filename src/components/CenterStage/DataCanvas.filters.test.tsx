import React, { useState } from 'react'
import { render, screen, fireEvent } from '@testing-library/react'
import { expect, test, vi } from 'vitest'
import { DataCanvas } from './DataCanvas'
import type { FacetSelections } from '../LeftRail/FacetedFilters'
import { mockTracks } from '../../core/mockCatalog'

const gridRender = vi.hoisted(() => vi.fn())

vi.mock('./AlbumCoverGrid', () => ({ AlbumCoverGrid: () => { gridRender(); return <div>Album grid</div> } }))
vi.mock('../../hooks/useContainerBreakpoint', () => ({ useContainerBreakpoint: () => ({ containerRef: { current: null }, tier: 'wide', isUltrawide: false }) }))

function Harness({ initialFacets = {}, initialSearch = "", withTrack = false }: { initialFacets?: FacetSelections, initialSearch?: string, withTrack?: boolean }) {
  const [facets, setFacets] = useState<FacetSelections>(initialFacets)
  const [search, setSearch] = useState(initialSearch)
  return <DataCanvas viewMode="cover_grid" onViewModeChange={() => {}} searchQuery={search} onSearchChange={setSearch}
    works={[]} releases={[]} tracks={withTrack ? [mockTracks[0]] : []} totalLibraryTracksCount={1} facets={facets} onFacetChange={setFacets}
    onSelectTrack={() => {}} selectedTrackIds={new Set()} onToggleTrackSelection={() => {}} onSelectAllTracks={() => {}}
    onSelectVariant={() => {}} onInspectRelease={() => {}} onOpenSidecar={() => {}} onApplyBatchEdits={() => {}} onOpenImportModal={() => {}} />
}

test('draft filters apply together and dismissal discards changes', () => {
  render(<Harness />)
  const trigger = screen.getByRole('button', { name: /^filters$/i })
  fireEvent.click(trigger)
  fireEvent.click(screen.getByRole('button', { name: '2010s' }))
  expect(screen.queryByTitle('Remove Era filter')).toBeNull()
  fireEvent.click(screen.getByRole('button', { name: /apply filters/i }))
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
  expect((screen.getByLabelText('Search music') as HTMLInputElement).value).toBe('duet')
})


test('editor offers one set of filter categories and counts draft selections', () => {
  render(<Harness />)
  fireEvent.click(screen.getByRole('button', { name: /^filters$/i }))
  expect(screen.getByText('Unknown year')).toBeTruthy()
  expect(screen.queryByText('More filters')).toBeNull()
  expect(screen.getByText('Audio Format & Resolution')).toBeTruthy()
  expect(screen.getByText('Review Status')).toBeTruthy()
  fireEvent.click(screen.getByRole('button', { name: '2010s' }))
  expect(screen.getByRole('button', { name: 'Apply filters (1)' })).toBeTruthy()
})

test('encoding is drafted, applied, and removable without clearing other facets', () => {
  render(<Harness initialFacets={{ era: '2010s' }} />)
  fireEvent.click(screen.getByRole('button', { name: /^filters$/i }))
  fireEvent.click(screen.getByText('Audio Format & Resolution'))
  fireEvent.change(screen.getByLabelText('Encoding'), { target: { value: 'DSD' } })
  expect(screen.queryByTitle('Remove Encoding filter')).toBeNull()
  fireEvent.click(screen.getByRole('button', { name: 'Apply filters (2)' }))
  expect(screen.getByTitle('Remove Encoding filter')).toBeTruthy()
  fireEvent.click(screen.getByTitle('Remove Encoding filter'))
  expect(screen.queryByTitle('Remove Encoding filter')).toBeNull()
  expect(screen.getByTitle('Remove Era filter')).toBeTruthy()
})


test('changing a draft does not rerender the album grid', () => {
  gridRender.mockClear()
  render(<Harness withTrack />)
  fireEvent.click(screen.getByRole('button', { name: /^filters$/i }))
  const rendersBeforeDraft = gridRender.mock.calls.length
  expect(rendersBeforeDraft).toBeGreaterThan(0)
  fireEvent.click(screen.getByRole('button', { name: '2010s' }))
  expect(gridRender.mock.calls.length).toBe(rendersBeforeDraft)
})
