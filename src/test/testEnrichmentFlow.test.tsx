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
    geminiUsage:{replies:20,priced:20,estimatedTokenUsd:1.2,applied:10,usdPerField:0.12,searchMode:"never"},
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
    expect(page.getByText('Google Search off')).toBeTruthy()
    expect(page.getByText('$0.1200 per applied field')).toBeTruthy()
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

test('field routing exposes destinations and detects discrepancies per field',async()=>{
  const flow={fields:{since:100,routes:true,'24h':{deep:{
    apple_music:{'received:track_artist':108,'via:wikimedia:track_artist':103,'via:qwen:track_artist':5,moved:108},
    wikimedia:{'received:track_artist':108,track_artist:3,'applied:track_artist':3,'pending:track_artist':103,'via:qwen:track_artist':2,moved:2},
    qwen:{'search:unavailable':1,'audit:received:year':4,'audit:deterministic:year':1,'audit:investigated:year':2,'audit:cached:year':1,'audit:resolved:year':1,'audit:rejected:year':1,'audit:escalated:year':1,'received:track_artist':2,'review:track_artist':2},review:{track_artist:2}
  }},'1h':{deep:{gemini:{'received:composer':1,'applied:year':1,year:1}}}},steps:{},albums:{pending:0},jobs:[]}
  const page=render(<EnrichmentStatusPage client={{getEnrichmentFlow:async()=>flow} as unknown as EngineClient} onBack={vi.fn()} onClose={vi.fn()}/>)
  try{
    expect(await page.findByText('All fields accounted for')).toBeTruthy()
    fireEvent.click(page.getByText(/1 deterministic · 2 investigated · 1 validated · 1 forwarded/))
    expect(page.getByRole('table',{name:'Qwen field research'})).toBeTruthy()
    expect(page.getByText(/1 unavailable or backing off/)).toBeTruthy()
    fireEvent.click(page.getByRole('button',{name:'Apple Music fallback'}))
    const row=page.getByText('→ Wikipedia 103').closest('tr')!
    expect(row.querySelector('th')?.textContent).toBe('Singers')
    expect(row.cells[1].textContent).toBe('108')
    expect(row.cells[4].textContent).toContain('→ Qwen 5')
    expect(row.cells[4].textContent).toContain('→ Wikipedia 103')
    fireEvent.click(page.getByRole('button',{name:'Apple Music fallback'}))
    expect(page.queryByText('→ Wikipedia 103')).toBeNull()
    fireEvent.click(page.getByText('1h'))
    expect(page.getByRole('alert').textContent).toContain('2 unmatched counts')
  }finally{page.unmount()}
})
