// @vitest-environment happy-dom
import { act, fireEvent, render } from '@testing-library/react'
import { expect, test, vi } from 'vitest'
import { EnrichmentStatusPage } from '../components/Modals/EnrichmentStatusPage'
import type { EngineClient } from '../services/engineClient'

test('queue drilldown keeps the last idle snapshot, resumes and stops polling on exit',async()=>{
  vi.useFakeTimers()
  const flow = {
    steps:{quick:{apple_music:{passed:43,due:4},searxng:{passed:6}},deep:{gemini:{busy:25,due:7}}},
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
    expect(page.getByText('Active Channel')).toBeTruthy()
    expect(page.getByText('Deep Research')).toBeTruthy()
    expect(page.getByText('43')).toBeTruthy()
    expect(page.getByText('25')).toBeTruthy()
    expect(page.getAllByText('SearXNG')).toHaveLength(2)
    expect(page.getByText('7 queued for Gemini')).toBeTruthy()
    expect(page.getByText('2 replies ready')).toBeTruthy()
    expect(page.getAllByRole('table')).toHaveLength(2)
    expect(page.getAllByText('MusicBrainz')).toHaveLength(1)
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

test('field view separates handoffs and saved changes and switches windows locally',async()=>{
  const flow={fields:{since:100,'24h':{quick:{apple_music:{track_artist:7,moved:3},handoff:{year:2}}},'1h':{deep:{gemini:{composer:4}}}},steps:{},albums:{pending:0,completed:2,review:0},batch:{queued:0,ready:0,running:0},retryDue:0,jobs:[]}
  const read=vi.fn().mockResolvedValue(flow)
  const page=render(<EnrichmentStatusPage client={{getEnrichmentFlow:read} as unknown as EngineClient} onBack={vi.fn()} onClose={vi.fn()}/>)
  try {
    expect(await page.findByText('7 changes applied · 2 fields sent to Deep Research')).toBeTruthy()
    fireEvent.click(page.getByText('1h'))
    expect(page.getByText('4 changes applied · 0 fields sent to review')).toBeTruthy()
    fireEvent.click(page.getByText('Provider results'))
    expect(page.getAllByText('Hit rate')).toHaveLength(2)
    expect(read).toHaveBeenCalledOnce()
  }finally{page.unmount()}
})
