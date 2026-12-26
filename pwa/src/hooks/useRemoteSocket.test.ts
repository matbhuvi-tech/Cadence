import { act, renderHook, waitFor } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { useRemoteSocket } from './useRemoteSocket'
import { CoreClientError, createPwaCoreClient, type CoreSnapshot } from '../services/coreRemoteClient'
import { saveActiveServerProfile } from '../services/serverProfiles'

vi.mock('../services/coreRemoteClient', async (importOriginal) => ({
  ...await importOriginal<typeof import('../services/coreRemoteClient')>(),
  createPwaCoreClient: vi.fn(),
}))

const profile = {
  id: 'core', baseUrl: 'http://localhost:4040', port: 4040, token: '',
  label: 'Core', engineKind: 'core' as const, engineId: 'engine', libraryId: 'library',
}
const descriptor = {
  protocolVersion: 1, engineId: 'engine', libraryId: 'library', label: 'Core',
  capabilities: ['queue.coordinate'], ready: true,
}
const snapshot: CoreSnapshot = {
  engineId: 'engine', libraryId: 'library', revision: 1,
  catalog: { revision: 1, tracks: [], nextCursor: null },
  playback: { activity: 'playing', positionSeconds: 1 },
  queue: {
    entries: ['a', 'b', 'c'].map((entryId) => ({ entryId, trackId: 'same-track' })),
    currentEntryId: 'a', repeat: 'off', shuffle: false,
  },
  output: { id: 'renderer', label: 'Renderer', transport: 'upnp' },
}

function setup(initial = snapshot) {
  saveActiveServerProfile({ ...profile, outputLabel: 'Renderer' })
  const client = {
    prepare: vi.fn().mockResolvedValue({ descriptor, snapshot: initial }),
    getSnapshot: vi.fn().mockResolvedValue(initial),
    execute: vi.fn(),
    listOutputs: vi.fn().mockResolvedValue(null),
    scanOutputs: vi.fn().mockResolvedValue(null),
    setOutput: vi.fn(),
    setVolume: vi.fn(),
    setPurity: vi.fn(),
    browseDirectory: vi.fn().mockResolvedValue([]),
    listFolders: vi.fn().mockResolvedValue([]),
    addFolder: vi.fn(),
    removeFolder: vi.fn(),
    scanFolder: vi.fn(),
    getFolderScanStatus: vi.fn(),
    getRendererPacing: vi.fn(),
    saveRendererPacing: vi.fn(),
    searchTracks: vi.fn(),
    loadFullCatalog: vi.fn(),
    getUpnpPacer: vi.fn(),
    setUpnpPacer: vi.fn(),
  }
  vi.mocked(createPwaCoreClient).mockReturnValue(client)
  return { client, ...renderHook(useRemoteSocket) }
}

afterEach(() => {
  saveActiveServerProfile(null)
  vi.useRealTimers()
})

it('keeps the confirmed output when the engine does not expose an output list', async () => {
  const { result } = setup()
  await waitFor(() => expect(result.current.canRefreshOutputs).toBe(false))
  expect(result.current.outputDevices).toEqual(['Renderer'])
  expect(result.current.deviceError).toBeNull()
})

it('keeps the queue connected through one failed sync and advances on the next snapshot', async () => {
  vi.useFakeTimers()
  const { client, result } = setup()
  await act(async () => {})
  const next = { ...snapshot, revision: 2, queue: { ...snapshot.queue, currentEntryId: 'b' } }
  client.getSnapshot.mockRejectedValueOnce(new CoreClientError('unavailable')).mockResolvedValue(next)
  await act(() => vi.advanceTimersByTimeAsync(5000))
  expect(client.getSnapshot).toHaveBeenCalledTimes(1)
  expect(result.current.isConnected).toBe(true)
  expect(result.current.queue.currentQueueEntryId).toBe('a')
  await act(() => vi.advanceTimersByTimeAsync(5000))
  expect(result.current.isConnected).toBe(true)
  expect(result.current.queue.currentQueueEntryId).toBe('b')
  client.getSnapshot.mockRejectedValue(new CoreClientError('unavailable'))
  await act(() => vi.advanceTimersByTimeAsync(10000))
  expect(result.current.isConnected).toBe(false)
  expect(result.current.queue.currentQueueEntryId).toBe('b')
})

it('coalesces quick taps and retries the latest entry by ID after a revision conflict', async () => {
  const { client, result } = setup()
  await waitFor(() => expect(result.current.isConnected).toBe(true))
  const afterFirst = { ...snapshot, revision: 2, queue: { ...snapshot.queue, currentEntryId: 'b' } }
  const reordered = {
    ...afterFirst, revision: 3,
    queue: { ...afterFirst.queue, entries: [...snapshot.queue.entries].reverse() },
  }
  let finishFirst!: (value: CoreSnapshot) => void
  client.execute.mockReturnValueOnce(new Promise<CoreSnapshot>((resolve) => { finishFirst = resolve }))
    .mockRejectedValueOnce(new CoreClientError('stale_revision', undefined, reordered))
    .mockResolvedValueOnce({ ...reordered, revision: 4, queue: { ...reordered.queue, currentEntryId: 'c' } })

  await act(async () => {
    void result.current.jumpToQueueIndex(1, 'b')
    await Promise.resolve()
    void result.current.jumpToQueueIndex(0, 'a')
    void result.current.jumpToQueueIndex(2, 'c')
    finishFirst(afterFirst)
  })
  expect(client.execute.mock.calls.map(([command]) => [command.entryId, command.expectedRevision]))
    .toEqual([['b', 1], ['c', 2], ['c', 3]])
  expect(result.current.queue.currentQueueEntryId).toBe('c')
  expect(result.current.conflictEvent).toBeNull()
})

it('never retries a removed entry at its old index', async () => {
  const { client, result } = setup()
  await waitFor(() => expect(result.current.isConnected).toBe(true))
  const updated = {
    ...snapshot, revision: 2,
    queue: { ...snapshot.queue, entries: [snapshot.queue.entries[0], snapshot.queue.entries[2]] },
  }
  client.execute.mockRejectedValueOnce(new CoreClientError('stale_revision', undefined, updated))

  await act(async () => { await result.current.jumpToQueueIndex(1, 'b') })

  expect(client.execute).toHaveBeenCalledTimes(1)
  expect(result.current.conflictEvent).toBe('That track was removed from the queue. Choose another track.')
  expect(result.current.isConnected).toBe(true)
})

it('removes a group of queue entries in one Core command and retains the current entry', async () => {
  const { client, result } = setup()
  await waitFor(() => expect(result.current.isConnected).toBe(true))
  client.execute.mockResolvedValue({ ...snapshot, revision: 2, queue: { ...snapshot.queue, entries: [snapshot.queue.entries[0]] } })
  await act(async () => { await result.current.removeAlbum(['a', 'b', 'c']) })
  expect(client.execute).toHaveBeenCalledTimes(1)
  expect(client.execute.mock.calls[0][0]).toMatchObject({ operation: 'queue.replace', expectedRevision: 1, entries: [snapshot.queue.entries[0]] })
})

it('plays an album using one ordered selection command', async () => {
  const { client, result } = setup()
  const albumSnapshot: CoreSnapshot = {
    ...snapshot,
    catalog: { ...snapshot.catalog, tracks: [
      { id: 'disc2', title: 'Second disc', artist: 'Artist', album: 'Album', durationSeconds: 60, releaseId: 'rel', discNumber: 2, trackNumber: 1 },
      { id: 'disc1b', title: 'Second', artist: 'Artist', album: 'Album', durationSeconds: 60, releaseId: 'rel', discNumber: 1, trackNumber: 2 },
      { id: 'disc1a', title: 'First', artist: 'Artist', album: 'Album', durationSeconds: 60, releaseId: 'rel', discNumber: 1, trackNumber: 1 },
    ] },
  }
  client.prepare.mockResolvedValue({ descriptor, snapshot: albumSnapshot })
  client.getSnapshot.mockResolvedValue(albumSnapshot)
  client.execute.mockResolvedValue({ ...albumSnapshot, revision: 2 })
  await act(async () => { await result.current.retryConnection() })
  await waitFor(() => expect(result.current.isConnected).toBe(true))
  await act(async () => { await result.current.playRelease('rel') })
  expect(client.execute).toHaveBeenCalledTimes(1)
  expect(client.execute.mock.calls[0][0]).toMatchObject({
    operation: 'playback.control', action: 'play_selection', expectedRevision: 1,
    entries: [{ trackId: 'disc1a' }, { trackId: 'disc1b' }, { trackId: 'disc2' }],
  })
})

it('does not play a partial album while Core catalog pages are still loading', async () => {
  const { client, result } = setup()
  const partial = { ...snapshot, catalog: { ...snapshot.catalog, nextCursor: 'page_1' } }
  let finish!: (value: { descriptor: typeof descriptor, snapshot: CoreSnapshot }) => void
  client.prepare.mockImplementation((firstPage?: (value: CoreSnapshot) => void) => {
    firstPage?.(partial)
    return new Promise(resolve => { finish = resolve })
  })
  await act(async () => { void result.current.retryConnection(); await Promise.resolve() })
  await waitFor(() => expect(result.current.coreSnapshot?.catalog.nextCursor).toBe('page_1'))
  await act(async () => { expect(await result.current.playRelease('rel')).toBe(false) })
  expect(client.execute).not.toHaveBeenCalled()
  expect(result.current.conflictEvent).toMatch(/still loading/i)
  await act(async () => { finish({ descriptor, snapshot }) })
})

it('scans on explicit refresh without scanning on initial connect and selects non-RS130 outputs', async () => {
  const { client, result } = setup()
  client.listOutputs.mockResolvedValue([])
  client.scanOutputs.mockResolvedValue([
    { id: 'uuid:wiim-pro', label: 'WiiM Pro', transport: 'upnp', isActive: false },
  ])
  client.setOutput.mockResolvedValue(undefined)
  client.getSnapshot.mockResolvedValue({
    ...snapshot,
    revision: 2,
    output: { id: 'upnp-renderer', label: 'WiiM Pro', transport: 'upnp' },
  })

  await waitFor(() => expect(result.current.isConnected).toBe(true))
  expect(client.listOutputs).toHaveBeenCalledTimes(1)
  expect(client.scanOutputs).not.toHaveBeenCalled()

  await act(async () => { await result.current.refreshOutputDevices() })
  expect(client.scanOutputs).toHaveBeenCalledTimes(1)
  expect(result.current.canRefreshOutputs).toBe(true)
  expect(result.current.outputDevices).toContain('WiiM Pro')

  await act(async () => { await result.current.changeOutputDevice('WiiM Pro') })
  expect(client.setOutput).toHaveBeenCalledWith('uuid:wiim-pro')
  expect(result.current.status.activeDevice).toBe('WiiM Pro')
})

it('keeps Core connected and shows an actionable error on renderer_not_selected', async () => {
  const { client, result } = setup()
  await waitFor(() => expect(result.current.isConnected).toBe(true))
  client.execute.mockRejectedValueOnce(new CoreClientError('renderer_not_selected'))

  await act(async () => {
    expect(await result.current.playTrack('same-track')).toBe(false)
  })
  expect(result.current.isConnected).toBe(true)
  expect(result.current.error).toMatch(/No UPnP renderer is selected/i)
  expect(result.current.getLastCommandError()).toMatch(/No UPnP renderer is selected/i)
})

it('keeps Core connected on track_file_missing and insufficient_memory', async () => {
  const { client, result } = setup()
  await waitFor(() => expect(result.current.isConnected).toBe(true))

  client.execute.mockRejectedValueOnce(new CoreClientError('track_file_missing'))
  await act(async () => {
    expect(await result.current.playTrack('same-track')).toBe(false)
  })
  expect(result.current.isConnected).toBe(true)
  expect(result.current.error).toMatch(/not found in storage/i)

  client.execute.mockRejectedValueOnce(new CoreClientError('insufficient_memory'))
  await act(async () => {
    expect(await result.current.playTrack('same-track')).toBe(false)
  })
  expect(result.current.isConnected).toBe(true)
  expect(result.current.error).toMatch(/locked-RAM headroom/i)
})

it('auto-bootstraps same-origin Cadence Core in browser mode when no saved profile exists', async () => {
  localStorage.clear()
  const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
    new Response(
      JSON.stringify({
        ready: true,
        engineId: 'engine',
        libraryId: 'library',
        label: 'Headless Linux Core',
        tlsFingerprintSha256: 'abcd1234',
      }),
      { status: 200, headers: { 'Content-Type': 'application/json' } }
    )
  )
  const client = {
    prepare: vi.fn().mockResolvedValue({ descriptor, snapshot }),
    getSnapshot: vi.fn().mockResolvedValue(snapshot),
    execute: vi.fn(),
    listOutputs: vi.fn().mockResolvedValue([]),
    scanOutputs: vi.fn().mockResolvedValue([]),
    setOutput: vi.fn(),
    setVolume: vi.fn(),
    setPurity: vi.fn(),
    browseDirectory: vi.fn().mockResolvedValue([]),
    listFolders: vi.fn().mockResolvedValue([]),
    addFolder: vi.fn(),
    removeFolder: vi.fn(),
    scanFolder: vi.fn(),
    getFolderScanStatus: vi.fn(),
    getRendererPacing: vi.fn(),
    saveRendererPacing: vi.fn(),
  }
  vi.mocked(createPwaCoreClient).mockReturnValue(client as unknown as ReturnType<typeof createPwaCoreClient>)

  const { result } = renderHook(useRemoteSocket)
  await waitFor(() => expect(result.current.isConnected).toBe(true))
  expect(fetchSpy).toHaveBeenCalledWith(
    `${window.location.origin}/healthz`,
    expect.objectContaining({ method: 'GET' })
  )
  expect(result.current.activeProfile).toMatchObject({
    baseUrl: window.location.origin,
    engineKind: 'core',
    engineId: 'engine',
    libraryId: 'library',
  })
  fetchSpy.mockRestore()
})

it('appends a verified preview once and refuses stale or foreign previews', async () => {
  const tracks = ['x','y'].map(id => ({ id, title: id, album: '', artist: '', durationSeconds: 1 }))
  const current = { ...snapshot, catalog: { ...snapshot.catalog, tracks } }
  const { result, client } = setup(current)
  await waitFor(() => expect(result.current.isConnected).toBe(true))
  client.getSnapshot.mockResolvedValue(current)
  client.execute.mockResolvedValue({ ...current, revision: 2 })
  await act(async () => {
    expect(await result.current.queuePreview({ ...current, libraryId: 'other' }, ['x'])).toBe(false)
    expect(await result.current.queuePreview({ ...current, revision: 0 }, ['x'])).toBe(false)
    expect(await result.current.queuePreview(current, ['unknown'])).toBe(false)
  })
  expect(client.execute).not.toHaveBeenCalled()
  await act(async () => {
    expect(await result.current.queuePreview(current, ['y', 'x'])).toBe(true)
  })
  expect(client.execute).toHaveBeenCalledTimes(1)
  expect(client.execute).toHaveBeenCalledWith(expect.objectContaining({
    operation: 'queue.replace', expectedRevision: 1,
    entries: [...snapshot.queue.entries, expect.objectContaining({ trackId: 'y' }),
      expect.objectContaining({ trackId: 'x' })],
  }))
})
