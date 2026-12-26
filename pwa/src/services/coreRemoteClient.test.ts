import { expect, it, vi } from 'vitest'
import {
  classifyCorePacingPreset,
  CORE_ADMIT_TRACK_TIMEOUT_MS,
  CORE_CURATE_TIMEOUT_MS,
  CORE_DEFAULT_TIMEOUT_MS,
  createPwaCoreClient,
  getCoreRequestTimeoutMs,
  type CorePostFn,
} from './coreRemoteClient'

const profile = {
  id: 'core', baseUrl: 'http://localhost:4040', port: 4040, token: '',
  label: 'Core', engineKind: 'core' as const, engineId: 'engine', libraryId: 'library',
}

function clientWithOutputResponse(body: string) {
  const post: CorePostFn = async (_url, request) => ({
    ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
    body: JSON.parse(request).operation === 'outputs.list' ? body : JSON.stringify({
      ok: true,
      data: {
        protocolVersion: 1, engineId: 'engine', libraryId: 'library', label: 'Core',
        capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write'],
        ready: true,
      },
    }),
  })
  return createPwaCoreClient(profile, post)
}

it('recognizes the Core rejection for engines without the output-list operation', async () => {
  const client = clientWithOutputResponse('{"ok":false,"error":{"code":"invalid_payload"}}')
  await expect(client.listOutputs()).resolves.toBeNull()
})

it('keeps malformed output responses distinguishable from an unsupported operation', async () => {
  for (const body of ['invalid JSON', '{"ok":true,"data":{}}']) {
    const client = clientWithOutputResponse(body)
    await expect(client.listOutputs()).rejects.toMatchObject({ code: 'invalid_payload' })
  }
})

it('projects each Core track into the mobile filter metadata', async () => {
  const { projectCoreCatalogToReleases } = await import('./coreRemoteClient')
  const projected = projectCoreCatalogToReleases([
    { id: 't1', releaseId: 'r', album: 'Album', title: 'One', artist: 'Singer', durationSeconds: 30, format: 'FLAC', composerName: 'Composer', dynamicRange: 15, bitDepth: 24, sampleRate: 96000 },
  ])
  expect(projected.releases[0].trackFacets).toEqual([{ composer: 'Composer', performer: 'Singer', dr: 15, format: 'FLAC', sampleRate: 96000, bitDepth: 24 }])
})

function catalogClient(page: (cursor: string) => unknown) {
  const post: CorePostFn = async (_url, body) => {
    const request = JSON.parse(body)
    const track = (id: string) => ({ id, title: id, artist: 'Artist', album: 'Album', durationSeconds: 1 })
    const data = request.operation === 'core.hello'
      ? { protocolVersion: 1, engineId: 'engine', libraryId: 'library', label: 'Core', capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write'], ready: true }
      : request.operation === 'session.snapshot'
        ? { engineId: 'engine', libraryId: 'library', revision: 1, catalog: { revision: 1, tracks: [track('first')], nextCursor: 'page_1' }, queue: { entries: [], currentEntryId: null, repeat: 'off', shuffle: false }, playback: { activity: 'idle', positionSeconds: 0 }, output: null }
        : page(request.cursor)
    return { ok: true, status: 200, statusText: 'OK', errorKind: 'ok', body: JSON.stringify({ ok: true, data }) }
  }
  return createPwaCoreClient(profile, post)
}

it('does not silently truncate a catalog after 100 continuation pages', async () => {
  const client = catalogClient((cursor) => {
    const index = Number(cursor.slice(5))
    return { revision: 1, tracks: [{ id: `track-${index}`, title: 'Track', artist: 'Artist', album: 'Album', durationSeconds: 1 }], nextCursor: index < 101 ? `page_${index + 1}` : null }
  })
  const { snapshot } = await client.prepare()
  expect(snapshot.catalog.tracks.at(-1)?.id).toBe('track-101')
  expect(snapshot.catalog.nextCursor).toBeNull()
})

it('rejects malformed or revision-changing pages instead of marking the catalog complete', async () => {
  for (const page of [{ revision: 1, nextCursor: null }, { revision: 2, tracks: [], nextCursor: null }, { revision: 1, tracks: [], nextCursor: 'page_1' }]) {
    await expect(catalogClient(() => page).prepare()).rejects.toMatchObject({ code: 'invalid_payload' })
  }
})

it('uses the revision-bearing v2 catalog when the engine supports it', async () => {
  const requests: { operation: string, protocolVersion: number }[] = []
  const post: CorePostFn = async (_url, body) => {
    const req = JSON.parse(body)
    requests.push(req)
    const track = { id: 'first', title: 'First', artist: 'Artist', album: 'Album', durationSeconds: 1 }
    const data = req.operation === 'core.hello'
      ? { protocolVersion: req.protocolVersion, engineId: 'engine', libraryId: 'library', label: 'Core', capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write'], ready: true }
      : { engineId: 'engine', libraryId: 'library', revision: 1, catalog: { revision: 7, tracks: [track], nextCursor: null }, queue: { entries: [], currentEntryId: null, repeat: 'off', shuffle: false }, playback: { activity: 'idle', positionSeconds: 0 }, output: null }
    return { ok: true, status: 200, statusText: 'OK', errorKind: 'ok', body: JSON.stringify({ ok: true, data }) }
  }
  const { descriptor, snapshot } = await createPwaCoreClient(profile, post).prepare()
  expect(descriptor.protocolVersion).toBe(2)
  expect(snapshot.catalog.revision).toBe(7)
  expect(requests.find(r => r.operation === 'session.snapshot')?.protocolVersion).toBe(2)
})

it('stops requesting catalog pages when the engine selection changes', async () => {
  let active = true
  let pages = 0
  const post: CorePostFn = async (_url, body) => {
    const req = JSON.parse(body)
    const data = req.operation === 'core.hello'
      ? { protocolVersion: 1, engineId: 'engine', libraryId: 'library', label: 'Core', capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write'], ready: true }
      : req.operation === 'session.snapshot'
        ? { engineId: 'engine', libraryId: 'library', revision: 1, catalog: { revision: 0, tracks: [], nextCursor: 'page_1' }, queue: { entries: [], currentEntryId: null, repeat: 'off', shuffle: false }, playback: { activity: 'idle', positionSeconds: 0 }, output: null }
        : (pages++, active = false, { revision: 0, tracks: [{ id: 'one', durationSeconds: 1 }], nextCursor: 'page_2' })
    return { ok: true, status: 200, statusText: 'OK', errorKind: 'ok', body: JSON.stringify({ ok: true, data }) }
  }
  await expect(createPwaCoreClient(profile, post, () => active).prepare()).rejects.toMatchObject({ code: 'unavailable' })
  expect(pages).toBe(1)
})

it('exposes the confirmed first catalog page before waiting for continuation', async () => {
  let releasePage!: (value: unknown) => void
  const pending = new Promise<unknown>(resolve => { releasePage = resolve })
  const post: CorePostFn = async (_url, body) => {
    const req = JSON.parse(body)
    const data = req.operation === 'core.hello'
      ? { protocolVersion: 1, engineId: 'engine', libraryId: 'library', label: 'Core', capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write'], ready: true }
      : req.operation === 'session.snapshot'
        ? { engineId: 'engine', libraryId: 'library', revision: 1, catalog: { revision: 0, tracks: [{ id: 'first', title: 'First', artist: 'Artist', album: 'Album', durationSeconds: 1 }], nextCursor: 'page_1' }, queue: { entries: [], currentEntryId: null, repeat: 'off', shuffle: false }, playback: { activity: 'idle', positionSeconds: 0 }, output: null }
        : await pending
    return { ok: true, status: 200, statusText: 'OK', errorKind: 'ok', body: JSON.stringify({ ok: true, data }) }
  }
  const firstPage = vi.fn()
  const loading = createPwaCoreClient(profile, post).prepare(firstPage)
  await vi.waitFor(() => expect(firstPage).toHaveBeenCalledOnce())
  expect(firstPage.mock.calls[0][0].catalog.nextCursor).toBe('page_1')
  releasePage({ revision: 0, tracks: [], nextCursor: null })
  await loading
})

it('falls back to v1 when an older engine rejects v2 hello', async () => {
  const versions: number[] = []
  const post: CorePostFn = async (_url, body) => {
    const req = JSON.parse(body)
    versions.push(req.protocolVersion)
    const data = req.operation === 'core.hello'
      ? { protocolVersion: 1, engineId: 'engine', libraryId: 'library', label: 'Core', capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write'], ready: true }
      : { engineId: 'engine', libraryId: 'library', revision: 1, catalog: { revision: 0, tracks: [], nextCursor: null }, queue: { entries: [], currentEntryId: null, repeat: 'off', shuffle: false }, playback: { activity: 'idle', positionSeconds: 0 }, output: null }
    const response = req.protocolVersion === 2 ? { ok: false, error: { code: 'incompatible_protocol' } } : { ok: true, data }
    return { ok: true, status: 200, statusText: 'OK', errorKind: 'ok', body: JSON.stringify(response) }
  }
  const result = await createPwaCoreClient(profile, post).prepare()
  expect(result.descriptor.protocolVersion).toBe(1)
  expect(versions).toEqual([2, 1, 1])
})

it('scans outputs and maps renderer_not_selected and discovery_deferred cleanly', async () => {
  const post: CorePostFn = async (_url, body) => {
    const req = JSON.parse(body)
    if (req.operation === 'core.hello') {
      return {
        ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
        body: JSON.stringify({
          ok: true,
          data: {
            protocolVersion: 2, engineId: 'engine', libraryId: 'library', label: 'Core',
            capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write'],
            ready: true,
          },
        }),
      }
    }
    if (req.operation === 'outputs.scan') {
      return {
        ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
        body: JSON.stringify({
          ok: true,
          data: {
            outputs: [{ id: 'uuid:wiim-pro', displayName: 'WiiM Pro', transport: 'upnp', isActive: false, isAvailable: true }],
          },
        }),
      }
    }
    if (req.operation === 'playback.control') {
      return {
        ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
        body: JSON.stringify({ ok: false, error: { code: 'renderer_not_selected' } }),
      }
    }
    return {
      ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
      body: JSON.stringify({ ok: false, error: { code: 'discovery_deferred', reason: 'playback_active' } }),
    }
  }
  const client = createPwaCoreClient(profile, post)
  await expect(client.scanOutputs()).resolves.toEqual([
    { id: 'uuid:wiim-pro', label: 'WiiM Pro', transport: 'upnp', isActive: false },
  ])
  await expect(client.execute({
    operation: 'playback.control', action: 'play', trackId: 't1', commandId: 'c1', expectedRevision: 0,
  })).rejects.toMatchObject({ code: 'renderer_not_selected' })
})

it('browses directories, manages watched folders, and maps deferred_until_idle cleanly', async () => {
  const requests: Record<string, unknown>[] = []
  const post: CorePostFn = async (_url, body) => {
    const req = JSON.parse(body) as Record<string, unknown>
    requests.push(req)
    switch (req.operation) {
      case 'core.hello':
        return {
          ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
          body: JSON.stringify({
            ok: true,
            data: {
              protocolVersion: 2,
              engineId: 'engine',
              libraryId: 'library',
              label: 'Core',
              capabilities: [
                'catalog.read',
                'session.read',
                'playback.control',
                'queue.write',
                'folders.manage',
                'fs.browse',
              ],
              ready: true,
            },
          }),
        }
      case 'fs.browse':
        return {
          ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
          body: JSON.stringify({
            ok: true,
            data: {
              entries: [{ name: 'tamil', path: '/mnt/tamil', isDir: true, readable: true, isWatched: false }],
            },
          }),
        }
      case 'folders.list':
        return {
          ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
          body: JSON.stringify({
            ok: true,
            data: {
              folders: [
                {
                  id: 'f1',
                  path: '/mnt/tamil',
                  displayName: 'tamil',
                  scanMode: 'manual',
                  lastScannedAt: null,
                  trackCount: 0,
                  online: true,
                },
              ],
            },
          }),
        }
      case 'folders.add':
        return {
          ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
          body: JSON.stringify({
            ok: true,
            data: { id: 'f1' },
          }),
        }
      case 'folders.scan':
        return {
          ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
          body: JSON.stringify({
            ok: false,
            error: { code: 'deferred_until_idle', message: 'deferred_until_idle', retryAfterMs: 30000 },
          }),
        }
      case 'folders.scan.status':
        return {
          ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
          body: JSON.stringify({
            ok: true,
            data: {
              status: 'running',
              folderId: 'f1',
              path: '/mnt/tamil',
              processed: 42,
              errorCount: 0,
              errors: [],
              deferred: false,
            },
          }),
        }
      case 'folders.remove':
        return {
          ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
          body: JSON.stringify({ ok: true, data: { removed: true } }),
        }
      default:
        throw new Error(`unexpected operation ${String(req.operation)}`)
    }
  }

  const client = createPwaCoreClient(profile, post)
  await expect(client.browseDirectory('/mnt')).resolves.toEqual([
    { name: 'tamil', path: '/mnt/tamil', isDir: true, readable: true, isWatched: false },
  ])
  await expect(client.addFolder('/mnt/tamil', 'manual', 'tamil')).resolves.toBe('f1')
  await expect(client.listFolders()).resolves.toEqual([
    {
      id: 'f1',
      path: '/mnt/tamil',
      displayName: 'tamil',
      scanMode: 'manual',
      lastScannedAt: null,
      trackCount: 0,
      online: true,
    },
  ])
  await expect(client.getFolderScanStatus()).resolves.toMatchObject({
    status: 'running',
    folderId: 'f1',
    processed: 42,
  })
  await expect(client.scanFolder('f1')).rejects.toMatchObject({
    code: 'deferred_until_idle',
  })
  await expect(client.removeFolder('f1')).resolves.toBeUndefined()
  expect(requests.some((r) => r.operation === 'folders.add' && r.path === '/mnt/tamil')).toBe(true)
})

it('loads and saves UPnP renderer pacing presets and classifies ethernet vs wifi vs custom', async () => {
  const wired = {
    initialOverfeedMultiplier: 1.0,
    maxOverfeedMultiplier: 1.0,
    lockCruiseOnFillOrBackoff: true,
    retransOnlyBackoff: true,
    relativeWndDipPct: 92,
    initialLeadTargetMs: 1200,
    initialFillLeadMs: 1200,
  }
  const wifi = {
    initialOverfeedMultiplier: 1.08,
    maxOverfeedMultiplier: 1.12,
    lockCruiseOnFillOrBackoff: false,
    retransOnlyBackoff: false,
    relativeWndDipPct: null,
    initialLeadTargetMs: 1200,
    initialFillLeadMs: 1000,
  }
  let rejectSave = false
  const post: CorePostFn = async (_url, body) => {
    const req = JSON.parse(body) as Record<string, unknown>
    if (req.operation === 'core.hello') {
      return {
        ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
        body: JSON.stringify({
          ok: true,
          data: {
            protocolVersion: 2,
            engineId: 'engine',
            libraryId: 'library',
            label: 'Core',
            capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write'],
            ready: true,
          },
        }),
      }
    }
    if (req.operation === 'renderer.pacing.get') {
      return {
        ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
        body: JSON.stringify({
          ok: true,
          data: {
            rendererId: 'upnp-renderer',
            savedConfig: wired,
            wiredRecommendation: wired,
            wifiRecommendation: wifi,
          },
        }),
      }
    }
    if (req.operation === 'renderer.pacing.save') {
      if (rejectSave) {
        return {
          ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
          body: JSON.stringify({
            ok: false,
            error: {
              code: 'deferred_until_idle',
              message: 'Stop playback and wait for the 30s storage cooldown before saving UPnP pacing settings.',
            },
          }),
        }
      }
      return {
        ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
        body: JSON.stringify({
          ok: true,
          data: {
            rendererId: 'upnp-renderer',
            savedConfig: req.config,
            applyStatus: 'restart_required',
          },
        }),
      }
    }
    throw new Error(`unexpected operation ${String(req.operation)}`)
  }

  const client = createPwaCoreClient(profile, post)
  const settings = await client.getRendererPacing('upnp-renderer')
  expect(classifyCorePacingPreset(settings)).toBe('ethernet')

  const saved = await client.saveRendererPacing('upnp-renderer', wifi)
  expect(saved.applyStatus).toBe('restart_required')
  expect(
    classifyCorePacingPreset({
      ...settings,
      savedConfig: saved.savedConfig,
    })
  ).toBe('wifi')
  expect(
    classifyCorePacingPreset({
      ...settings,
      savedConfig: { ...wifi, initialFillLeadMs: 750 },
    })
  ).toBe('custom')

  rejectSave = true
  await expect(client.saveRendererPacing('upnp-renderer', wired)).rejects.toMatchObject({
    code: 'deferred_until_idle',
  })
})

it('uses 180s timeout for track-admitting commands and forwards timeoutMs to postJson', async () => {
  expect(getCoreRequestTimeoutMs({ operation: 'queue.replace', entries: [] })).toBe(CORE_ADMIT_TRACK_TIMEOUT_MS)
  expect(getCoreRequestTimeoutMs({ operation: 'playback.control', action: 'play', trackId: 't1' })).toBe(CORE_ADMIT_TRACK_TIMEOUT_MS)
  expect(getCoreRequestTimeoutMs({ operation: 'playback.control', action: 'play_selection', entries: [] })).toBe(CORE_ADMIT_TRACK_TIMEOUT_MS)
  expect(getCoreRequestTimeoutMs({ operation: 'queue.control', action: 'next' })).toBe(CORE_ADMIT_TRACK_TIMEOUT_MS)
  expect(getCoreRequestTimeoutMs({ operation: 'queue.control', action: 'modes' })).toBe(CORE_DEFAULT_TIMEOUT_MS)
  expect(getCoreRequestTimeoutMs({ operation: 'playback.control', action: 'pause' })).toBe(CORE_DEFAULT_TIMEOUT_MS)
  expect(getCoreRequestTimeoutMs({ operation: 'curate.inspect_album' })).toBe(CORE_CURATE_TIMEOUT_MS)

  const seenTimeouts: Array<{ op: string; timeoutMs?: number }> = []
  const post: CorePostFn = async (_url, body, timeoutMs) => {
    const req = JSON.parse(body) as Record<string, unknown>
    seenTimeouts.push({ op: String(req.operation), timeoutMs })
    if (req.operation === 'core.hello') {
      return {
        ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
        body: JSON.stringify({
          ok: true,
          data: {
            protocolVersion: 1, engineId: 'engine', libraryId: 'library', label: 'Core',
            capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write', 'queue.coordinate', 'queue.play_selection'],
            ready: true,
          },
        }),
      }
    }
    return {
      ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
      body: JSON.stringify({ ok: false, error: { code: 'not_ready' } }),
    }
  }
  const client = createPwaCoreClient(profile, post)
  await expect(client.execute({
    operation: 'playback.control', action: 'play', trackId: 'dsd256', commandId: 'c1', expectedRevision: 0,
  })).rejects.toMatchObject({ code: 'not_ready' })
  expect(seenTimeouts).toEqual([
    { op: 'core.hello', timeoutMs: CORE_DEFAULT_TIMEOUT_MS },
    { op: 'playback.control', timeoutMs: CORE_ADMIT_TRACK_TIMEOUT_MS },
  ])
})

it('reads and updates the UPnP pacer and renderer configuration through Core', async () => {
  const requests: Record<string, unknown>[] = []
  const config = { initialOverfeedMultiplier: 1, maxOverfeedMultiplier: 1, lockCruiseOnFillOrBackoff: true, retransOnlyBackoff: true, relativeWndDipPct: 92, initialLeadTargetMs: 1200, initialFillLeadMs: 1200 }
  const post: CorePostFn = async (_url, body) => {
    const req = JSON.parse(body); requests.push(req)
    const data = req.operation === 'core.hello' ? { protocolVersion: 2, engineId: 'engine', libraryId: 'library', label: 'Core', capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write'], ready: true } : req.operation === 'renderer.pacing.get' ? { rendererId: 'speaker', savedConfig: config, wiredRecommendation: config, wifiRecommendation: config } : req.operation === 'renderer.pacing.save' ? { applyStatus: 'restart_required', savedConfig: config } : { pacerEnabled: req.enabled ?? true }
    return { ok: true, status: 200, statusText: 'OK', errorKind: 'ok', body: JSON.stringify({ ok: true, data }) }
  }
  const client = createPwaCoreClient(profile, post)
  expect(await client.getUpnpPacer()).toBe(true)
  expect(await client.setUpnpPacer(false)).toBe(false)
  expect((await client.getRendererPacing('speaker')).savedConfig).toEqual(config)
  await client.saveRendererPacing('speaker', config)
  expect(requests.map(r => r.operation)).toEqual(['player.upnp_pacer', 'player.upnp_pacer', 'core.hello', 'renderer.pacing.get', 'renderer.pacing.save'])
  expect(requests[4]).toMatchObject({ rendererId: 'speaker', config, engineId: 'engine', libraryId: 'library', protocolVersion: 2 })
})

it('accepts core.hello with ready=false so Remote stays connected for recovery', async () => {
  const post: CorePostFn = async (_url, body) => {
    const req = JSON.parse(body)
    const data = req.operation === 'core.hello'
      ? {
          protocolVersion: 1, engineId: 'engine', libraryId: 'library', label: 'Core',
          capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write'],
          ready: false,
        }
      : {
          engineId: 'engine', libraryId: 'library', revision: 3,
          catalog: { revision: 0, tracks: [], nextCursor: null },
          queue: { entries: [], currentEntryId: null, repeat: 'off', shuffle: false },
          playback: { activity: 'idle', positionSeconds: 0 },
          output: null,
        }
    return { ok: true, status: 200, statusText: 'OK', errorKind: 'ok', body: JSON.stringify({ ok: true, data }) }
  }
  const client = createPwaCoreClient(profile, post)
  const prepared = await client.prepare()
  expect(prepared.descriptor.ready).toBe(false)
})

it('parses track_file_missing and insufficient_memory as structured CoreClientErrors', async () => {
  for (const code of ['track_file_missing', 'insufficient_memory'] as const) {
    const post: CorePostFn = async (_url, body) => {
      const req = JSON.parse(body)
      if (req.operation === 'core.hello') {
        return {
          ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
          body: JSON.stringify({
            ok: true,
            data: {
              protocolVersion: 1, engineId: 'engine', libraryId: 'library', label: 'Core',
              capabilities: ['catalog.read', 'session.read', 'playback.control', 'queue.write'],
              ready: true,
            },
          }),
        }
      }
      return {
        ok: true, status: 200, statusText: 'OK', errorKind: 'ok',
        body: JSON.stringify({ ok: false, error: { code } }),
      }
    }
    const client = createPwaCoreClient(profile, post)
    await expect(client.execute({
      operation: 'playback.control', action: 'play', trackId: 't1', commandId: 'c1', expectedRevision: 0,
    })).rejects.toMatchObject({ code })
  }
})
