// @vitest-environment happy-dom
import { act, fireEvent, render } from '@testing-library/react'
import { expect, test, vi } from 'vitest'
import { EnrichmentStatusPage } from '../components/Modals/EnrichmentStatusPage'
import type { EngineClient } from '../services/engineClient'

test('queue drilldown keeps the last idle snapshot, resumes and stops polling on exit',async()=>{
  vi.useFakeTimers()
  const flow = {
    albums:{pending:5,completed:20,review:3}, retryDue:12,
    batch:{queued:7,running:25,ready:2},
    evaluation:{active:1,due:0,batch:2,musicbrainzOnly:12,other:3},
    evidenceAlbums:4, waits:[{provider:'musicbrainz',albums:7,due:3,reason:'Circuit delay',next:2000000000}],
    jobs:[{kind:'legacy',provider:'gemini',phase:'evidence',count:5},{kind:'legacy',provider:'gemini',phase:'delayed',count:18}],
  }
  const read=vi.fn().mockResolvedValueOnce(flow).mockResolvedValueOnce(null)
    .mockResolvedValue({...flow,retryDue:2})
  const back=vi.fn()
  const page=render(<EnrichmentStatusPage client={{getEnrichmentFlow:read} as unknown as EngineClient} onBack={back} onClose={vi.fn()}/>)
  try{
    await act(async()=>{await vi.advanceTimersByTimeAsync(1)})
    expect(page.getByText('7 saved')).toBeTruthy()
    expect(page.getByText('4 distinct albums')).toBeTruthy()
    expect(page.getByText('0 due for evaluation')).toBeTruthy()
    expect(page.getByText('Only MusicBrainz pending')).toBeTruthy()
    expect(page.getByText('Circuit delay')).toBeTruthy()
    expect(page.getByText(new Date(2000000000000).toLocaleString())).toBeTruthy()
    expect(page.getByText('7 queued')).toBeTruthy()
    expect(page.getByText('18 legacy Gemini jobs')).toBeTruthy()
    await act(async()=>{await vi.advanceTimersByTimeAsync(15000)})
    expect(page.getByText(/Waiting for idle/)).toBeTruthy()
    expect(page.getByText('12 retries due')).toBeTruthy()
    await act(async()=>{await vi.advanceTimersByTimeAsync(15000)})
    expect(page.getByText('2 retries due')).toBeTruthy()
    fireEvent.click(page.getByText(/Engine Storage/))
    expect(back).toHaveBeenCalledOnce()
    page.unmount()
    await vi.advanceTimersByTimeAsync(30000)
    expect(read).toHaveBeenCalledTimes(3)
  }finally{page.unmount();vi.useRealTimers()}
})
