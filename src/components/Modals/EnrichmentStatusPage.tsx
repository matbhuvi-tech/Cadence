import { useEffect, useState } from 'react'
import type { EngineClient, EnrichmentFlow, EnrichmentStep } from '../../services/engineClient'

type Row = [string, string, string]
const active: Row[] = [
  ['apple_music','Apple Music','Identify the album and tracks'],
  ['wikimedia','Wikipedia','Check soundtrack credits'],
  ['discovery','Film discovery','Request alternate titles when needed'],
  ['searxng','SearXNG','Find candidate film pages'],
  ['qwen','Qwen','Suggest spellings or align credits'],
  ['applied','Auto-apply','Albums completed in Active'],
  ['handoff','Send to Deep Research','Albums needing more evidence'],
]
const deep: Row[] = [
  ['reuse','Reuse saved evidence','Matching album results, including misses'],
  ['apple_music','Apple Music','Fallback when evidence is missing'],
  ['wikimedia','Wikipedia','Missing film or track credits'],
  ['discovery','Film discovery','Fallback title request'],
  ['searxng','SearXNG','Candidate pages on fallback'],
  ['qwen','Qwen','Missing alignment or singer evidence'],
  ['gemini','Gemini Batch','Research eligible gaps'],
  ['acoustid','AcoustID','Identify unresolved recordings'],
  ['musicbrainz','MusicBrainz','Complete AcoustID recording details'],
  ['tracks','Track decisions','Applied track credits'],
  ['applied','Auto-apply','Albums completed in Deep Research'],
  ['review','Manual review','Unresolved albums'],
]

function Channel({flow,channel}:{flow:EnrichmentFlow;channel:'quick'|'deep'}){
  const quick=channel==='quick'
  const stats=flow.steps?.[channel]
  const due=quick ? flow.albums.pending : flow.evaluation?.due ?? flow.jobs.filter(j=>j.kind==='deep'&&j.phase==='due').reduce((n,j)=>n+j.count,0)
  const fmt=(n=0)=>n.toLocaleString()
  return <section className="overflow-hidden rounded-lg border border-[#423e36] bg-[#1B1C1E]">
    <header className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
      <h2 className="text-base font-semibold">{quick?'Active Channel':'Deep Research'}</h2>
      <span className="text-sm text-[#e6c361]">{fmt(due)} albums due</span>
    </header>
    <table className="w-full text-right text-sm tabular-nums">
      <thead className="bg-black/20 text-xs text-[#c9bfae]">
        <tr>{['Step','Due','Busy','Held','Passed','Empty'].map((title,i)=>
          <th key={title} className={i?'px-2 py-2':'px-4 py-2 text-left'}>{title}</th>)}</tr>
      </thead>
      <tbody>{(quick?active:deep).map(([id,label,hint],i)=>{
        const step:EnrichmentStep=stats?.[id]??{}
        const held=(step.waiting??0)+(step.blocked??0)+(step.error??0)
        const busy=step.busy??0
        const outcome=['applied','review','handoff','tracks','reuse'].includes(id)
        const inline=outcome||['discovery','searxng'].includes(id)
        return <tr key={id} className={busy?'border-t border-emerald-400/20 bg-emerald-500/10':'border-t border-white/5'}>
          <th scope="row" className="py-2 pl-4 text-left font-medium">
            <span className="mr-2 text-xs text-[#a79e90]">{String(i+1).padStart(2,'0')}</span>{label}
            <span className="block pl-5 text-xs font-normal text-[#b7bec6]">{hint}</span>
          </th>
          <td className="px-2">{inline?'—':fmt(step.due)}</td>
          <td className={busy?'px-2 font-bold text-emerald-300':'px-2 text-[#aeb4bc]'}>{outcome||id==='searxng'?'—':fmt(busy)}</td>
          <td className={held?'px-2 text-amber-300':'px-2'}>{outcome||id==='searxng'?'—':fmt(held)}</td>
          <td className="px-2 font-medium text-emerald-300">{fmt(step.passed)}</td>
          <td className="px-2 text-[#c5cbd2]">{outcome&&id!=='tracks'?'—':fmt(step.empty)}</td>
        </tr>
      })}</tbody>
    </table>
  </section>
}

export function QueueMap({flow}:{flow:EnrichmentFlow}){
  return <>
    <div className="mb-4 flex flex-wrap gap-x-6 gap-y-2 text-sm text-[#d6cdbd]">
      <span>{flow.albums.completed.toLocaleString()} auto-applied</span>
      <span>{flow.albums.review.toLocaleString()} awaiting review</span>
      <span>{flow.batch.queued.toLocaleString()} queued for Gemini</span>
      <span>{flow.batch.running.toLocaleString()} in batch</span>
      <span>{flow.batch.ready.toLocaleString()} replies ready</span>
      <span>{flow.retryDue.toLocaleString()} retries due</span>
    </div>
    {!flow.steps && <p className="mb-3 text-sm text-amber-300">Update the Playback Engine to see step metrics.</p>}
    {flow.steps && <div className="grid min-w-[500px] grid-cols-[repeat(auto-fit,minmax(490px,1fr))] items-start gap-4">
      <Channel flow={flow} channel="quick"/><Channel flow={flow} channel="deep"/>
    </div>}
    <p className="mt-3 text-xs leading-5 text-[#B7BEC6]">
      Due, busy and held show current jobs. Held includes retries and failures. Passed and empty show the latest result per item and step in 24 hours.
      Provider results count jobs with or without data. Gemini counts returned replies. Decision rows count albums or tracks.
      Reuse counts saved lookups, including empty responses. Film discovery includes search and spelling suggestions. A dash means no separate queue or result. Steps run only when needed.
    </p>
  </>
}

export function EnrichmentStatusPage({client,onBack,onClose}:{client:EngineClient;onBack:()=>void;onClose:()=>void}){
  const [snapshot,setSnapshot]=useState<{flow:EnrichmentFlow;time:string}>()
  const [state,setState]=useState('Reading queues…')
  useEffect(()=>{
    let disposed=false, pending=false
    async function refresh(){
      if(pending||disposed||document.hidden)return
      pending=true
      try{
        if(!client.getEnrichmentFlow) throw Error()
        const flow=await client.getEnrichmentFlow()
        if(disposed)return
        if(!flow){setState('Waiting for idle playback and cooldown');return}
        setSnapshot({flow,time:new Date().toLocaleTimeString()})
        setState('Refreshes every 15 seconds while idle')
      }catch{
        if(!disposed)setState('Queue data unavailable. Check the Playback Engine connection and version.')
      }finally{pending=false}
    }
    void refresh()
    const timer=setInterval(refresh,15000)
    document.addEventListener('visibilitychange',refresh)
    return ()=>{disposed=true;clearInterval(timer);document.removeEventListener('visibilitychange',refresh)}
  },[client])
  return <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-5" onClick={e=>{if(e.target===e.currentTarget)onBack()}}>
    <section role="dialog" aria-modal="true" aria-labelledby="flow-title" className="flex max-h-[92vh] w-full max-w-6xl flex-col overflow-hidden rounded-lg border border-[#4D4637] bg-[#141618] text-[#E3E2E4] shadow-2xl"
      onKeyDown={e=>{
        if(e.key==='Escape'){e.stopPropagation();onBack()}
        if(e.key==='Tab'){
          const controls=e.currentTarget.querySelectorAll<HTMLElement>('button,[tabindex="0"]')
          const first=controls[0],last=controls[controls.length-1]
          if(e.shiftKey&&e.target===first){e.preventDefault();last.focus()}
          if(!e.shiftKey&&e.target===last){e.preventDefault();first.focus()}
        }
      }}>
      <header className="flex items-center justify-between gap-4 border-b border-[#4D4637] bg-[#1B1C1E] px-6 py-4">
        <div><button autoFocus onClick={onBack} className="text-xs text-[#E6C361] hover:underline">← Engine Storage &amp; Library Folders</button>
          <h1 id="flow-title" className="mt-1 text-xl font-semibold">Enrichment status</h1></div>
        <div className="ml-auto text-right text-xs text-[#D0C5B1]"><span role="status">{state}</span>
          {snapshot&&<div className="mt-1">Last updated {snapshot.time}</div>}</div>
        <button className="p-2 text-xl" aria-label="Close enrichment status" onClick={onClose}>×</button>
      </header>
      <div tabIndex={0} className="overflow-auto p-4">
        {snapshot&&<QueueMap flow={snapshot.flow}/>}
      </div>
    </section>
  </div>
}
