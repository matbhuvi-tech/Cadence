import { useEffect, useState } from 'react'
import type { EngineClient, EnrichmentFlow } from '../../services/engineClient'

const providers = [
  ['apple_music','Apple Music'], ['musicbrainz','MusicBrainz'], ['wikimedia','Wikipedia'],
  ['qwen','Qwen + SearXNG'], ['gemini','Gemini'], ['acoustid','AcoustID'],
]

export function QueueMap({ flow }: { flow: EnrichmentFlow }) {
  const { albums, batch, jobs } = flow
  const sum = (match: (job: EnrichmentFlow['jobs'][number]) => boolean) =>
    jobs.reduce((n,j) => n + (match(j) ? j.count : 0),0)
  const due = sum(j => j.phase === 'due' && j.kind === 'deep')
  const delayed = sum(j => j.phase === 'delayed' && !!j.provider)
  const legacy = sum(j => j.kind === 'legacy' && j.phase !== 'evidence')
  const evidence = sum(j => j.phase === 'evidence') + batch.ready
  function box(x:number,y:number,label:string,w=150,tone='blue'){
    const [fill,stroke,color] = tone==='amber' ? ['#332a17','#796235','#ebca77'] :
      tone==='green' ? ['#123128','#255c49','#83e2b9'] : ['#092b48','#25516e','#a7d8ff']
    return <g><rect x={x-w/2} y={y} width={w} height={38} rx={10} fill={fill} stroke={stroke}/>
      <text x={x} y={y+24} fill={color} fontSize={14} fontWeight={600}>{label}</text></g>
  }
  function edge(path:string,x:number,y:number,n:number,label:string){
    const caption=n.toLocaleString()+' '+label
    const w=caption.length*6.7+18
    return <g><path d={path} stroke="#778593" strokeWidth={1.35} fill="none" markerEnd="url(#flow-arrow)"/>
      <rect x={x-w/2} y={y-11} width={w} height={22} rx={7} fill="#181e24" stroke={n?'#475562':'#303942'}/>
      <text x={x} y={y+4} fontSize={12} fill={n?'#f3f5f7':'#9ca9b5'}>{caption}</text></g>
  }
  return <><svg viewBox="0 0 1080 780" className="w-full min-w-[930px]" textAnchor="middle" role="group" aria-label="Enrichment queue sizes">
    <defs><marker id="flow-arrow" markerWidth="7" markerHeight="7" refX="6" refY="3" orient="auto"><path d="M0 0 L6 3 L0 6" stroke="#9eacb9" fill="none"/></marker></defs>
    {box(465,4,'SQLite durable work queue',246)}
    {edge('M465 42 V86',465,63,albums.pending+due+batch.queued,'entries')}
    {box(465,88,'Idle-aware dispatcher',212)}
    {edge('M400 126 V140 H160 V198',160,167,albums.pending,'albums due')}
    {edge('M465 126 V198',465,162,due,'jobs due')}
    {edge('M530 126 V140 H770 V198',770,167,batch.queued,'queued')}
    {box(160,200,'Active channel',194)}
    {box(465,200,'Deep research channel',224)}
    {box(770,200,'Gemini Batch channel',210)}
    {edge('M160 238 V283 H395 V302',160,260,sum(j=>j.kind==='quick'&&j.phase==='due'),'requests due')}
    {edge('M465 238 V302',465,266,sum(j=>j.kind==='research'&&j.phase==='due'),'requests due')}
    {edge('M770 238 V283 H535 V302',770,260,batch.queued,'to submit')}
    {box(465,304,'Provider admission controls',250)}
    {edge('M590 323 H975 V525',975,392,delayed,'delayed')}
    {box(975,527,'Delayed queue',146,'amber')}
    {edge('M1048 546 H1068 V107 H573',933,107,flow.retryDue,'retries due')}
    {providers.map(([id,name],i)=>{
      const x=77+i*151
      const count=sum(j=>j.provider===id && (j.phase==='due'||j.phase==='leased')&&j.kind!=='legacy')
      const ready=sum(j=>j.provider===id&&j.phase==='evidence')
      return <g key={id}>
        {edge('M465 342 V360 H'+x+' V422',x,390,id==='gemini'?batch.running:count,id==='gemini'?'in batch':'open')}
        {box(x,424,name,143)}
        {edge('M'+x+' 462 V514 H'+(405+i*24)+' V536',x,488,ready+(id==='gemini'?batch.ready:0),'saved')}
      </g>
    })}
    {box(465,538,'Evidence store',188)}
    <g textAnchor="start" fontSize={13} fill="#b5c4d2">
      <text x={578} y={553}>{evidence.toLocaleString()} saved results</text>
      {flow.evidenceAlbums!==undefined&&<text x={578} y={573}>{flow.evidenceAlbums.toLocaleString()} distinct albums</text>}
    </g>
    <g fontSize={13} fill="#b5c4d2" textAnchor="start">
      <text x={18} y={566} fill="#e6c361" fontWeight={600}>Deep album jobs</text>
      <text x={18} y={590}>{due.toLocaleString()} due · {sum(j=>j.kind==='deep' && j.phase==='leased').toLocaleString()} leased</text>
      <text x={18} y={612}>{sum(j=>j.kind==='deep' && j.phase==='delayed').toLocaleString()} waiting for their retry time</text>
    </g>
    {edge('M465 576 V622',465,598,flow.evaluation?.due ?? due,'due for evaluation')}
    {box(465,624,'Final reconciliation',210)}
    {edge('M420 662 V676 H298 V732',298,701,albums.completed,'auto-applied')}
    {edge('M510 662 V676 H632 V732',632,701,albums.review,'albums')}
    {box(298,734,'Completed',190,'green')}
    {box(632,734,'Manual review',190,'amber')}
    {flow.blocked!==undefined&&<text x={975} y={620} fill="#e2bc81" fontSize={12}>{flow.blocked.toLocaleString()} blocked provider jobs</text>}
    {batch.failed!==undefined&&<text x={975} y={644} fill="#e2bc81" fontSize={12}>{batch.failed.toLocaleString()} failed batch requests</text>}
    <text x={975} y={594} fill="#d6bf90" fontSize={12}>{legacy.toLocaleString()} legacy Gemini jobs</text>
  </svg>
  {flow.evaluation && <section className="mt-4 border-t border-white/10 pt-4">
    <h2 className="font-semibold">Deep research by album</h2>
    <dl className="mt-3 grid grid-cols-5 gap-3 text-sm text-[#B7BEC6]">
      {Object.entries({'Evaluating':flow.evaluation.active,'Due for evaluation':flow.evaluation.due,
        'Waiting for Batch':flow.evaluation.batch,'Only MusicBrainz pending':flow.evaluation.musicbrainzOnly,
        'Other delays':flow.evaluation.other}).map(([label,value])=><div key={label}>
          <dt>{label}</dt><dd className="text-lg font-semibold text-white">{value.toLocaleString()}</dd>
        </div>)}
    </dl>
  </section>}
  {flow.waits && <section className="mt-4 border-t border-white/10 pt-4">
    <h2 className="font-semibold">Outstanding provider requests</h2>
    <p className="my-2 text-xs text-[#B7BEC6]">Each row counts distinct albums, including track requests. Albums can appear under several providers. An optional lookup can remain open while an album is evaluated.</p>
    {flow.waits.length===0 ? <p>No pending provider requests.</p> :
    <table className="w-full text-left text-sm">
      <thead className="text-[#d6bf90]"><tr>{['Provider','Albums','Due now','Reason','Next scheduled retry'].map(label=><th key={label} className="py-2 pr-4">{label}</th>)}</tr></thead>
      <tbody>{flow.waits.map(w=><tr key={w.provider} className="border-t border-white/10">
        <th scope="row" className="py-2 pr-4">{providers.find(([id])=>id===w.provider)?.[1] ?? w.provider}</th>
        <td>{w.albums.toLocaleString()}</td><td>{w.due.toLocaleString()}</td>
        <td className="pr-4">{w.reason.split(',').join(', ')}</td>
        <td>{w.next===null?'—':new Date(w.next*1000).toLocaleString()}</td>
      </tr>)}</tbody>
    </table>}
  </section>}</>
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
        {snapshot&&<><QueueMap flow={snapshot.flow}/>
          <p className="mt-3 border-t border-white/10 pt-3 text-xs leading-5 text-[#B7BEC6]">Counts show the current SQLite records at each step. One album can have multiple jobs. Due means the job timer has elapsed. Provider limits and parent album timers can still block it. Open requests are due or leased. Saved results include legacy Gemini evidence and ready Batch replies. Final reconciliation runs inside each deep evaluation. Due albums may still need research. Manual review excludes albums still waiting for deep research or retries. Blocked jobs and failed batch requests are technical failures.</p></>}
      </div>
    </section>
  </div>
}
