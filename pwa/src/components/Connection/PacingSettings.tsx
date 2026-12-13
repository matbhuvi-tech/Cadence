import { useEffect, useMemo, useState } from 'react';
import { createPwaCoreClient, type RendererPacingSettings, type RendererPacingValues } from '../../services/coreRemoteClient';
import type { ServerProfile } from '../../types/remote';

export function PacingSettings({ profile, output }: { profile: ServerProfile; output: { id: string; label: string; transport: string } | null }) {
  const client = useMemo(() => createPwaCoreClient(profile), [profile]);
  const [open, setOpen] = useState(false);
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [settings, setSettings] = useState<RendererPacingSettings | null>(null);
  const [form, setForm] = useState<RendererPacingValues | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState('');
  const [error, setError] = useState('');
  const rendererId = output?.transport === 'upnp' ? output.id : null;
  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setEnabled(null); setSettings(null); setForm(null); setError(''); setMessage('');
    void client.getUpnpPacer().then(value => { if (!cancelled) setEnabled(value); }).catch(() => { if (!cancelled) setError('Could not load UPnP pacer.'); });
    if (rendererId) void client.getRendererPacing(rendererId).then(value => {
      if (!cancelled) { setSettings(value); setForm(value.savedConfig); }
    }).catch(() => { if (!cancelled) setError('Could not load renderer pacing settings.'); });
    return () => { cancelled = true; };
  }, [client, open, rendererId]);
  async function toggle() {
    if (enabled === null) return;
    setBusy(true); setError('');
    try { setEnabled(await client.setUpnpPacer(!enabled)); }
    catch { setError('Could not change UPnP pacing.'); }
    finally { setBusy(false); }
  }
  async function save() {
    if (!rendererId || !form) return;
    setBusy(true); setError(''); setMessage('');
    try { await client.saveRendererPacing(rendererId, form); setMessage('Saved for this renderer. Restart the playback engine to apply the settings.'); }
    catch { setError('Could not save pacing settings. Check the values and try again.'); }
    finally { setBusy(false); }
  }
  const fields = [
    ['initialOverfeedMultiplier', 'Initial overfeed multiplier', 0.5, 2, 0.001],
    ['maxOverfeedMultiplier', 'Max overfeed multiplier', 0.5, 2, 0.001],
    ['relativeWndDipPct', 'Window dip threshold (%)', 1, 99, 1],
    ['initialLeadTargetMs', 'Initial lead target (ms)', 0, 30000, 50],
    ['initialFillLeadMs', 'Initial fill lead (ms)', 0, 30000, 50],
  ] as const;
  return <section className="rounded-2xl border border-zinc-800 bg-zinc-900 p-4">
    <button type="button" className="min-h-12 w-full text-left font-semibold text-white" aria-expanded={open} onClick={() => setOpen(!open)}>Renderer pacing {open ? '▾' : '▸'}</button>
    {open && <div className="space-y-4">
      <div className="flex items-center justify-between gap-3"><div><p className="font-medium">UPnP Stream Pacer</p><p className="text-sm text-zinc-400">Turn off to stream unpaced via TCP flow control.</p></div>
        <button type="button" role="switch" aria-label="UPnP Stream Pacer" aria-checked={enabled === true} disabled={enabled === null || busy} onClick={() => void toggle()} className="min-h-12 min-w-12 rounded-lg bg-zinc-700 px-3 disabled:opacity-50">{enabled === null ? '…' : enabled ? 'On' : 'Off'}</button></div>
      {!rendererId && <p className="text-sm text-zinc-400">Select a UPnP renderer to edit its pacing settings.</p>}
      {rendererId && settings && form && <form className="space-y-3" onSubmit={event => { event.preventDefault(); void save(); }}>
        <p className="text-sm text-zinc-400">Settings for {output?.label}. Recommendations change this form until saved.</p>
        <div className="flex flex-wrap gap-2">{([['Ethernet', settings.wiredRecommendation], ['Wi-Fi', settings.wifiRecommendation]] as const).map(([label, values]) => <button type="button" key={label} className="min-h-12 rounded-lg bg-zinc-800 px-3" onClick={() => { setForm({ ...values }); setMessage('Recommendation loaded. Save to use these values.'); }}>{label} recommended</button>)}</div>
        {fields.map(([key, label, min, max, step]) => <label key={key} className="block text-sm text-zinc-300">{label}<input className="mt-1 min-h-12 w-full rounded-lg border border-zinc-700 bg-black px-3 text-white" type="number" min={min} max={max} step={step} required={key !== 'relativeWndDipPct'} value={form[key] ?? ''} onChange={event => setForm({ ...form, [key]: event.target.value === '' && key === 'relativeWndDipPct' ? null : Number(event.target.value) })} /></label>)}
        {([['lockCruiseOnFillOrBackoff', 'Cruise lock on fill/backoff'], ['retransOnlyBackoff', 'Retransmission only backoff']] as const).map(([key, label]) => <label key={key} className="flex min-h-12 items-center gap-3"><input type="checkbox" className="h-5 w-5" checked={form[key]} onChange={event => setForm({ ...form, [key]: event.target.checked })} />{label}</label>)}
        <p className="text-sm text-zinc-400">Initial fill multiplier: 1.18 (fixed)</p>
        <button type="submit" disabled={busy} className="min-h-12 rounded-lg bg-amber-400 px-4 font-semibold text-black disabled:opacity-50">Save pacing settings</button>
      </form>}
      {message && <p role="status" className="text-sm text-emerald-300">{message}</p>}{error && <p role="alert" className="text-sm text-rose-300">{error}</p>}
    </div>}
  </section>;
}
