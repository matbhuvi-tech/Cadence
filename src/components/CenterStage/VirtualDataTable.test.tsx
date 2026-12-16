import { fireEvent, render, screen } from '@testing-library/react'
import { expect, test, vi } from 'vitest'
import type { Release, Track } from '../../core/types'
import { VirtualDataTable } from './VirtualDataTable'

const play = vi.fn()
vi.mock('../../context/AudioPlayerContext', () => ({ useAudioPlayer: () => ({ playTrack: play }) }))
vi.mock('../../context/EngineControllerContext', () => ({ useOptionalEngineController: () => null }))
vi.mock('../common/PanoramicAtmosphericBackdrop', () => ({ PanoramicAtmosphericBackdrop: () => null }))
vi.mock('../common/ArtworkHoverPreview', () => ({ ArtworkHoverPreview: () => null }))

test('100k expanded tracks mount a bounded window, scroll to the last album and preserve play scope', () => {
  const releases = Array.from({ length:10000 },(_,i)=>({id:'r'+i,title:'Album '+i,artistCredit:'Artist'} as Release))
  const tracks = Array.from({length:100000},(_,i)=>({id:String(i),releaseId:'r'+Math.floor(i/10),
    title:'Track '+i,trackNumber:i%10+1,format:'FLAC',artistCredit:'Singer'} as Track))
  const start = performance.now()
  const {container} = render(<VirtualDataTable tracks={tracks} releases={releases} onSelectTrack={vi.fn()}
    selectedTrackIds={new Set()} onSelectAll={vi.fn()} onToggleTrackSelection={vi.fn()}
    onOpenMultiEdit={vi.fn()} onOpenSidecar={vi.fn()} />)
  console.info('100k initial table render including grouping (ms)', performance.now()-start)
  expect(screen.getAllByText(/^Track \d/).length).toBeLessThan(40)
  fireEvent.click(screen.getByText('Collapse All'))
  expect(screen.queryByText('Track 0')).toBeNull()
  fireEvent.click(screen.getByText('Expand All'))
  const list = container.querySelector('.overflow-y-auto')!
  fireEvent.scroll(list,{target:{scrollTop:7399200}})
  fireEvent.doubleClick(screen.getByText('Track 99999'))
  expect(play.mock.calls[0][0].id).toBe('99999')
  expect(play.mock.calls[0][1]).toHaveLength(10)
  expect(screen.queryByText('Track 0')).toBeNull()
}, 20000)
