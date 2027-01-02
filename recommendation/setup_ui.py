"""Loopback-only Setup & Guided AI Model Manager UI (default http://127.0.0.1:8444)."""
import asyncio
import hashlib
import os
from pathlib import Path
import secrets

from aiohttp import web

from addon_installer import AddonManager, PACK_ORDER, atomic_write_json, read_json_dict
from llm_intent import validate_loopback_url


SETUP_HTML = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>Cadence Recommendation Engine — Setup</title>
<style>
  :root {
    --bg: #0c0d10; --card: #15171c; --card-alt: #1b1e25; --border: rgba(255,255,255,0.09);
    --text: #f3f4f6; --muted: #9ca3af; --accent: #f0c97a; --ok: #34d399; --warn: #fbbf24; --err: #f87171;
  }
  * { box-sizing: border-box; }
  body { margin: 0; font-family: "Segoe UI", system-ui, -apple-system, sans-serif; background: var(--bg); color: var(--text); }
  .wrap { max-width: 980px; margin: 0 auto; padding: 28px 20px 56px; }
  header { display: flex; justify-content: space-between; align-items: center; gap: 16px; margin-bottom: 24px; flex-wrap: wrap; }
  h1 { font-size: 22px; margin: 0; font-weight: 600; letter-spacing: -0.01em; }
  .subtitle { color: var(--muted); font-size: 13px; margin-top: 4px; }
  .card { background: var(--card); border: 1px solid var(--border); border-radius: 14px; padding: 18px 20px; margin-bottom: 16px; }
  .card h2 { font-size: 15px; margin: 0 0 12px; font-weight: 600; }
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(210px, 1fr)); gap: 12px; }
  .stat { background: var(--card-alt); border: 1px solid var(--border); border-radius: 10px; padding: 12px; }
  .stat-label { font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--muted); }
  .stat-val { font-size: 14px; font-weight: 600; margin-top: 4px; word-break: break-word; }
  .row { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; margin-top: 10px; }
  label { display: block; font-size: 12px; color: var(--muted); margin-bottom: 6px; }
  input[type="text"], input[type="number"] {
    width: 100%; background: #0e1014; color: var(--text); border: 1px solid var(--border);
    border-radius: 8px; padding: 9px 11px; font-size: 13px;
  }
  .btn {
    background: var(--card-alt); color: var(--text); border: 1px solid var(--border);
    border-radius: 8px; padding: 8px 13px; font-size: 13px; font-weight: 500; cursor: pointer;
    text-decoration: none; display: inline-flex; align-items: center; gap: 6px;
  }
  .btn:hover:not(:disabled) { border-color: rgba(255,255,255,0.22); }
  .btn:disabled { opacity: 0.5; cursor: default; }
  .btn-primary { background: var(--accent); color: #14110b; border-color: transparent; font-weight: 600; }
  .btn-primary:hover:not(:disabled) { filter: brightness(1.06); }
  .badge { font-size: 11px; padding: 3px 8px; border-radius: 999px; font-weight: 600; border: 1px solid var(--border); }
  .ok { color: var(--ok); border-color: rgba(52,211,153,0.35); background: rgba(52,211,153,0.1); }
  .warn { color: var(--warn); border-color: rgba(251,191,36,0.35); background: rgba(251,191,36,0.1); }
  .err { color: var(--err); border-color: rgba(248,113,113,0.35); background: rgba(248,113,113,0.1); }
  .pack { background: var(--card-alt); border: 1px solid var(--border); border-radius: 12px; padding: 14px 16px; margin-bottom: 10px; }
  .pack-head { display: flex; justify-content: space-between; align-items: flex-start; gap: 12px; flex-wrap: wrap; }
  .pack-title { font-size: 14px; font-weight: 600; }
  .pack-desc { font-size: 12.5px; color: var(--muted); margin-top: 4px; max-width: 680px; }
  .pack-meta { font-size: 11.5px; color: var(--muted); margin-top: 6px; }
  pre {
    background: #0a0b0e; border: 1px solid var(--border); border-radius: 8px; padding: 10px;
    font-size: 11.5px; color: #cbd5e1; max-height: 180px; overflow: auto; white-space: pre-wrap; margin: 10px 0 0;
  }
  details summary { cursor: pointer; color: var(--muted); font-size: 13px; font-weight: 500; }
  .mono { font-family: ui-monospace, SFMono-Regular, Consolas, monospace; }
  #toast {
    position: fixed; bottom: 20px; right: 20px; background: #1f242d; border: 1px solid var(--border);
    padding: 10px 14px; border-radius: 10px; font-size: 13px; opacity: 0; transition: opacity 0.2s; pointer-events: none;
  }
  #toast.show { opacity: 1; }
</style>
</head>
<body>
<div class="wrap">
  <header>
    <div>
      <h1>Cadence Recommendation Engine</h1>
      <div class="subtitle">Local Setup &amp; Guided AI Model Manager (this PC only)</div>
    </div>
    <div class="row" style="margin-top:0">
      <button class="btn" id="refreshBtn">Refresh Status</button>
      <button class="btn btn-primary" id="restartBtn">Restart Engine</button>
    </div>
  </header>

  <section class="card">
    <h2>Connection &amp; Pairing</h2>
    <div class="grid">
      <div class="stat">
        <div class="stat-label">Recommendation Address</div>
        <div class="stat-val mono" id="engineUrl">Loading…</div>
      </div>
      <div class="stat">
        <div class="stat-label">Ingest Token (for Playback Engine)</div>
        <div class="stat-val mono" id="ingestToken">Hidden</div>
      </div>
      <div class="stat">
        <div class="stat-label">Core Engine Status</div>
        <div class="stat-val"><span class="badge ok">Running</span></div>
      </div>
    </div>
    <div class="row">
      <button class="btn" id="copyUrlBtn">Copy Address</button>
      <button class="btn" id="toggleTokenBtn">Show Token</button>
      <button class="btn" id="copyTokenBtn">Copy Token</button>
      <button class="btn" id="rotateTokenBtn">Rotate Token</button>
      <a class="btn" href="/api/cert" download="server.pem">Download server.pem</a>
    </div>
    <div style="margin-top:16px">
      <label for="originsInput">Allowed Playback Engine / Remote Origins (comma-separated)</label>
      <div class="row" style="margin-top:0">
        <input type="text" id="originsInput" style="flex:1;min-width:260px" placeholder="https://localhost, https://192.168.1.10:4040" />
        <button class="btn btn-primary" id="saveOriginsBtn">Save &amp; Restart</button>
      </div>
    </div>
  </section>

  <section class="card">
    <h2>Hardware Readiness</h2>
    <div class="grid" id="hwGrid">
      <div class="stat"><div class="stat-label">NVIDIA GPU</div><div class="stat-val">Checking…</div></div>
      <div class="stat"><div class="stat-label">Memory / Disk Free</div><div class="stat-val">Checking…</div></div>
      <div class="stat"><div class="stat-label">Ollama</div><div class="stat-val">Checking…</div></div>
      <div class="stat"><div class="stat-label">WSL2 (Essentia)</div><div class="stat-val">Checking…</div></div>
    </div>
  </section>

  <section class="card">
    <h2>AI Capabilities</h2>
    <div id="packsList"></div>
  </section>

  <section class="card">
    <details>
      <summary>Advanced Settings &amp; Engine Logs</summary>
      <div class="grid" style="margin-top:14px">
        <div>
          <label for="maskInput">CPU Affinity Mask (excludes Core 0 &amp; 1)</label>
          <input type="text" id="maskInput" />
        </div>
        <div>
          <label for="quotaInput">Audio Staging Quota (MiB)</label>
          <input type="number" id="quotaInput" min="256" step="256" />
        </div>
        <div>
          <label for="llmUrlInput">Local LLM Endpoint</label>
          <input type="text" id="llmUrlInput" placeholder="http://127.0.0.1:11434 or http://127.0.0.1:47831/v1" />
        </div>
        <div>
          <label for="llmModelInput">Local LLM Model</label>
          <input type="text" id="llmModelInput" placeholder="e.g. qwen4-35b-a3b-gsq-rco-iq3_s" />
        </div>
      </div>
      <div class="row">
        <button class="btn" id="saveAdvancedBtn">Save Advanced &amp; Restart</button>
      </div>
      <pre id="engineLog">No log output yet.</pre>
    </details>
  </section>
</div>
<div id="toast"></div>
<script>
let current = null;
let tokenVisible = false;
let pollTimer = null;

function toast(msg) {
  const el = document.getElementById('toast');
  el.textContent = msg;
  el.classList.add('show');
  setTimeout(() => el.classList.remove('show'), 2200);
}

function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
}

function render(data) {
  current = data;
  document.getElementById('engineUrl').textContent = data.engine_url || '';
  const tok = data.ingest_token || 'Not generated';
  document.getElementById('ingestToken').textContent = tokenVisible ? tok : (data.ingest_token ? '••••••••••••••••' : 'Not set');
  document.getElementById('toggleTokenBtn').textContent = tokenVisible ? 'Hide Token' : 'Show Token';
  if (document.activeElement.id !== 'originsInput') {
    document.getElementById('originsInput').value = (data.config.origins || []).join(', ');
  }
  if (document.activeElement.id !== 'maskInput') {
    document.getElementById('maskInput').value = data.config.mask != null ? '0x' + Number(data.config.mask).toString(16) : '';
  }
  if (document.activeElement.id !== 'quotaInput') {
    document.getElementById('quotaInput').value = data.config.audio_stage_quota_mib || 4096;
  }
  if (document.activeElement.id !== 'llmUrlInput') {
    document.getElementById('llmUrlInput').value = data.config.llm_url || '';
  }
  if (document.activeElement.id !== 'llmModelInput') {
    document.getElementById('llmModelInput').value = data.config.llm_model || '';
  }

  const hw = data.hardware;
  const gpuText = hw.gpu.present ? `${hw.gpu.name} (${hw.gpu.vram_mib ? Math.round(hw.gpu.vram_mib / 1024) + ' GB' : 'GPU'})` : 'Not detected (CPU mode)';
  const memText = `${hw.ram_gib != null ? hw.ram_gib + ' GB RAM' : 'RAM ?'} · ${hw.disk_free_gib != null ? hw.disk_free_gib + ' GB free' : 'Disk ?'}`;
  const llmLabel = hw.ollama.backend === 'openai' ? 'Local LLM (OpenAI)' : 'Ollama';
  const ollamaText = hw.ollama.running ? `Running (${hw.ollama.models.length} models)` : (hw.ollama.installed ? 'Installed (not running)' : 'Not installed');
  const wslText = hw.wsl.essentia_ready ? 'Ubuntu-24.04 + Essentia ready' : (hw.wsl.ubuntu_installed ? 'Ubuntu-24.04 ready' : (hw.wsl.available ? 'WSL2 present (needs Ubuntu)' : 'Not installed'));
  document.getElementById('hwGrid').innerHTML = `
    <div class="stat"><div class="stat-label">NVIDIA GPU</div><div class="stat-val">${escapeHtml(gpuText)}</div></div>
    <div class="stat"><div class="stat-label">Memory / Disk Free</div><div class="stat-val">${escapeHtml(memText)}</div></div>
    <div class="stat"><div class="stat-label">${escapeHtml(llmLabel)}</div><div class="stat-val">${escapeHtml(ollamaText)}</div></div>
    <div class="stat"><div class="stat-label">WSL2 (Essentia)</div><div class="stat-val">${escapeHtml(wslText)}</div></div>
  `;

  let anyRunning = false;
  const packsHtml = data.packs.map(p => {
    const j = p.job || {};
    if (j.state === 'running') anyRunning = true;
    let badgeClass = p.installed ? 'ok' : (j.state === 'failed' ? 'err' : 'warn');
    let badgeLabel = p.installed ? 'Installed' : (j.state === 'running' ? 'Installing…' : (j.state === 'action_required' ? 'Action Needed' : (j.state === 'failed' ? 'Failed' : 'Not Installed')));
    const actions = {Stopped: 'Start', Disabled: 'Enable', Unavailable: 'Retry / Verify'};
    if (p.search_state && j.state === 'running') { badgeLabel = 'Checking…'; badgeClass = 'warn'; }
    if (p.search_state && !['running','failed','action_required'].includes(j.state)) {
      badgeLabel = escapeHtml(p.search_state);
      badgeClass = p.search_state === 'Installed' ? 'ok' : 'warn';
    }
    const btnHtml = p.can_install
      ? `<button class="btn ${p.installed ? '' : 'btn-primary'}" onclick="installPack('${p.id}')" ${j.state === 'running' ? 'disabled' : ''}>${j.state === 'running' ? 'Installing…' : (actions[p.search_state] || (p.installed ? 'Reinstall / Verify' : 'Install'))}</button>`
      : '';
    const logHtml = (j.logs && j.logs.length) ? `<pre>${escapeHtml(j.logs.join('\\n'))}</pre>` : '';
    return `<div class="pack">
      <div class="pack-head">
        <div>
          <div class="pack-title">${escapeHtml(p.title)} <span class="badge ${badgeClass}">${badgeLabel}</span></div>
          <div class="pack-desc">${escapeHtml(p.description)}</div>
          <div class="pack-meta">${escapeHtml(p.size_hint)} · ${escapeHtml(p.requirements)}</div>
        </div>
        <div>${btnHtml}</div>
      </div>
      ${logHtml}
    </div>`;
  }).join('');
  document.getElementById('packsList').innerHTML = packsHtml;
  document.getElementById('engineLog').textContent = data.log_tail || 'No log output yet.';

  if (anyRunning && !pollTimer) {
    pollTimer = setInterval(() => loadStatus(false), 1500);
  } else if (!anyRunning && pollTimer) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
}

async function loadStatus(refreshHw = false) {
  const res = await fetch('/api/status' + (refreshHw ? '?refresh=1' : ''));
  const data = await res.json();
  render(data);
}

async function installPack(id) {
  const res = await fetch('/api/addons/' + id + '/install', { method: 'POST' });
  const data = await res.json();
  if (!res.ok) { toast(data.error || 'Failed to start installer'); return; }
  toast('Started setup for ' + id);
  await loadStatus(false);
}

async function saveConfig(patch) {
  const res = await fetch('/api/config', {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(patch)
  });
  const data = await res.json();
  if (!res.ok) { toast(data.error || 'Invalid settings'); return; }
  toast('Saved. Restarting engine…');
  await fetch('/api/restart', { method: 'POST' });
}

document.getElementById('refreshBtn').onclick = () => loadStatus(true).then(() => toast('Status refreshed'));
document.getElementById('restartBtn').onclick = async () => {
  await fetch('/api/restart', { method: 'POST' });
  toast('Restart requested…');
};
document.getElementById('copyUrlBtn').onclick = async () => {
  if (!current?.engine_url) return;
  await navigator.clipboard.writeText(current.engine_url);
  toast('Copied address');
};
document.getElementById('toggleTokenBtn').onclick = () => { tokenVisible = !tokenVisible; if (current) render(current); };
document.getElementById('copyTokenBtn').onclick = async () => {
  if (!current?.ingest_token) return;
  await navigator.clipboard.writeText(current.ingest_token);
  toast('Copied ingest token');
};
document.getElementById('rotateTokenBtn').onclick = async () => {
  const res = await fetch('/api/token/rotate', { method: 'POST' });
  const data = await res.json();
  if (!res.ok) { toast(data.error || 'Could not rotate token'); return; }
  tokenVisible = true;
  toast('Token rotated. Update your Playback Engine.');
  await loadStatus(false);
};
document.getElementById('saveOriginsBtn').onclick = () => {
  const origins = document.getElementById('originsInput').value.split(',').map(s => s.trim()).filter(Boolean);
  saveConfig({ origins });
};
document.getElementById('saveAdvancedBtn').onclick = () => {
  const maskStr = document.getElementById('maskInput').value.trim();
  const quota = Number(document.getElementById('quotaInput').value || 4096);
  const llmUrl = document.getElementById('llmUrlInput').value.trim();
  const llmModel = document.getElementById('llmModelInput').value.trim();
  const patch = {
    audio_stage_quota_mib: quota,
    llm_url: llmUrl,
    llm_model: llmModel || null,
  };
  if (maskStr) patch.mask = maskStr;
  saveConfig(patch);
};

loadStatus(true);
</script>
</body>
</html>
"""


def _read_log_tail(log_path: Path, max_bytes: int = 8192) -> str:
    if not log_path.is_file():
        return ""
    try:
        size = log_path.stat().st_size
        with log_path.open("rb") as fh:
            if size > max_bytes:
                fh.seek(size - max_bytes)
            return fh.read().decode("utf8", "replace")
    except OSError:
        return ""


def create_setup_app(
    data_dir: Path,
    config_path: Path,
    cert_path: Path,
    engine_url: str,
    on_restart=None,
    manager: AddonManager | None = None,
) -> web.Application:
    data_dir = Path(data_dir)
    config_path = Path(config_path)
    cert_path = Path(cert_path)
    addon_manager = manager or AddonManager(data_dir, config_path, on_restart=on_restart)
    log_path = data_dir / "logs" / "engine.log"

    async def index(_request):
        return web.Response(text=SETUP_HTML, content_type="text/html", headers={"Cache-Control": "no-store"})

    async def api_status(request):
        refresh = request.query.get("refresh") == "1"
        cfg = read_json_dict(config_path)
        hw = await asyncio.to_thread(addon_manager.hardware, refresh)
        packs = await asyncio.to_thread(addon_manager.pack_statuses, False)
        return web.json_response(
            {
                "engine_url": engine_url,
                "ingest_token": cfg.get("ingest_token", ""),
                "config": {k: v for k, v in cfg.items() if k != "ingest_token"},
                "hardware": hw,
                "packs": packs,
                "log_tail": _read_log_tail(log_path),
            },
            headers={"Cache-Control": "no-store"},
        )

    async def api_config(request):
        body = await request.json()
        if not isinstance(body, dict):
            return web.json_response({"error": "Expected JSON object"}, status=400)
        cfg = read_json_dict(config_path)
        if "origins" in body:
            origins = body["origins"]
            if not isinstance(origins, list) or not all(isinstance(o, str) and o.strip() for o in origins):
                return web.json_response({"error": "Invalid origins list"}, status=400)
            cfg["origins"] = [o.strip().rstrip("/") for o in origins]
        if "mask" in body:
            try:
                mask = int(str(body["mask"]), 0)
            except ValueError:
                return web.json_response({"error": "Invalid CPU affinity mask"}, status=400)
            if mask < 4 or mask & 3:
                return web.json_response({"error": "Mask must reserve CPUs 0 and 1 (>= 0x4)"}, status=400)
            cfg["mask"] = mask
        if "audio_stage_quota_mib" in body:
            try:
                quota = int(body["audio_stage_quota_mib"])
            except (TypeError, ValueError):
                return web.json_response({"error": "Invalid quota"}, status=400)
            if quota < 256:
                return web.json_response({"error": "Quota must be at least 256 MiB"}, status=400)
            cfg["audio_stage_quota_mib"] = quota
        if "llm_url" in body:
            raw_url = body["llm_url"]
            if raw_url is None:
                cfg.pop("llm_url", None)
            elif not isinstance(raw_url, str):
                return web.json_response({"error": "Invalid LLM URL"}, status=400)
            elif not raw_url.strip():
                cfg.pop("llm_url", None)
            else:
                try:
                    cfg["llm_url"] = validate_loopback_url(raw_url.strip())
                except ValueError as exc:
                    return web.json_response({"error": str(exc)}, status=400)
        if "llm_model" in body:
            raw_model = body["llm_model"]
            if raw_model is None:
                cfg["llm_model"] = None
            elif not isinstance(raw_model, str):
                return web.json_response({"error": "Invalid LLM model"}, status=400)
            else:
                cfg["llm_model"] = raw_model.strip() or None
        atomic_write_json(config_path, cfg)
        return web.json_response({"saved": True})

    async def api_rotate_token(_request):
        token = secrets.token_urlsafe(32)
        digest = hashlib.sha256(token.encode("utf8")).hexdigest()
        data_dir.mkdir(parents=True, exist_ok=True)
        (data_dir / "ingest.key").write_text(digest, encoding="utf8")
        cfg = read_json_dict(config_path)
        cfg["ingest_token"] = token
        atomic_write_json(config_path, cfg)
        if on_restart:
            on_restart()
        return web.json_response({"ingest_token": token})

    async def api_cert(_request):
        if not cert_path.is_file():
            return web.json_response({"error": "Certificate not found"}, status=404)
        return web.Response(
            body=cert_path.read_bytes(),
            content_type="application/x-pem-file",
            headers={
                "Content-Disposition": 'attachment; filename="server.pem"',
                "Cache-Control": "no-store",
            },
        )

    async def api_addon_install(request):
        pack_id = request.match_info["pack"]
        if pack_id not in PACK_ORDER:
            return web.json_response({"error": "Unknown pack"}, status=404)
        try:
            res = addon_manager.start_install(pack_id)
            return web.json_response(res)
        except ValueError as exc:
            return web.json_response({"error": str(exc)}, status=400)

    async def api_addon_status(request):
        pack_id = request.match_info["pack"]
        try:
            return web.json_response(addon_manager.job_status(pack_id))
        except ValueError as exc:
            return web.json_response({"error": str(exc)}, status=404)

    async def api_restart(_request):
        if on_restart:
            on_restart()
        return web.json_response({"restarting": bool(on_restart)})

    app = web.Application()
    app.router.add_get("/", index)
    app.router.add_get("/api/status", api_status)
    app.router.add_post("/api/config", api_config)
    app.router.add_post("/api/token/rotate", api_rotate_token)
    app.router.add_get("/api/cert", api_cert)
    app.router.add_post("/api/addons/{pack}/install", api_addon_install)
    app.router.add_get("/api/addons/{pack}/status", api_addon_status)
    app.router.add_post("/api/restart", api_restart)
    return app
