import assert from 'node:assert/strict'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { test } from 'vitest'
import { StorageManagerModal } from '../components/Modals/StorageManagerModal'
import {
  formatRelativeScanTime,
} from '../components/Modals/StorageFolderRow'
import {
  findDependentFoldersForShare,
} from '../components/Modals/NetworkConnectionsModal'
import type {
  EngineFolderRecord,
  EngineNetworkShareRecord,
} from '../core/coreProtocol'
import type { WatchedFolder } from '../core/types'

test('formatRelativeScanTime formats null, minutes, hours, days, weeks, and older dates', () => {
  const now = Date.parse('2026-12-25T15:00:00Z')

  assert.equal(formatRelativeScanTime(null, now), 'Never scanned')
  assert.equal(formatRelativeScanTime('', now), 'Never scanned')
  assert.equal(formatRelativeScanTime('not-a-date', now), 'Never scanned')
  assert.equal(formatRelativeScanTime('2026-12-25T14:59:40Z', now), 'Just now')
  assert.equal(formatRelativeScanTime('2026-12-25T14:45:00Z', now), '15m ago')
  assert.equal(formatRelativeScanTime('2026-12-25 13:00:00', now), '2h ago')
  assert.equal(formatRelativeScanTime('2026-12-22T15:00:00Z', now), '3d ago')
  assert.equal(formatRelativeScanTime('2026-12-11T15:00:00Z', now), '2w ago')
  assert.equal(
    formatRelativeScanTime('2026-11-01T15:00:00Z', now),
    new Date(Date.parse('2026-11-01T15:00:00Z')).toLocaleDateString(),
  )
})

test('findDependentFoldersForShare matches exact mounts, nested paths, and UNC paths only', () => {
  const share: EngineNetworkShareRecord = {
    id: 'smb_1',
    server: '192.168.1.6',
    share: 'Music',
    mountPath: '/tmp/cadence-mounts/smb_music',
    displayName: 'NAS Music',
    readOnly: true,
    mounted: true,
  }

  const folders: EngineFolderRecord[] = [
    {
      id: 'f_exact',
      path: '/tmp/cadence-mounts/smb_music',
      displayName: 'Music Root',
      scanMode: 'auto_idle',
      lastScannedAt: null,
      trackCount: 10,
      online: true,
    },
    {
      id: 'f_nested',
      path: '/tmp/cadence-mounts/smb_music/Classical',
      displayName: 'Classical',
      scanMode: 'auto_idle',
      lastScannedAt: null,
      trackCount: 50,
      online: true,
    },
    {
      id: 'f_prefix_collision',
      path: '/tmp/cadence-mounts/smb_music_backup/Jazz',
      displayName: 'Backup Jazz',
      scanMode: 'auto_idle',
      lastScannedAt: null,
      trackCount: 20,
      online: true,
    },
    {
      id: 'f_unc',
      path: '//192.168.1.6/Music/Tamil',
      displayName: 'Tamil',
      scanMode: 'auto_idle',
      lastScannedAt: null,
      trackCount: 100,
      online: true,
    },
    {
      id: 'f_local',
      path: '/Volumes/MusicArchive/Apple',
      displayName: 'Apple',
      scanMode: 'auto_idle',
      lastScannedAt: null,
      trackCount: 15,
      online: true,
    },
  ]

  const dependentIds = findDependentFoldersForShare(share, folders).map((f) => f.id)
  assert.deepEqual(dependentIds, ['f_exact', 'f_nested', 'f_unc'])
})

test('StorageManagerModal renders 4 summary cards, collapsed rows by default, Auto when idle without Manual toggle, and Online (Network) badge', () => {
  const watchedFolders: WatchedFolder[] = [
    {
      id: 'wf_local',
      mountId: 'm_local',
      folderPath: '/Volumes/MusicArchive/Apple',
      displayName: 'Apple',
      scanMode: 'realtime',
      isEnabled: true,
      lastScannedTimestamp: '2026-12-25T13:00:00Z',
      trackCount: 173,
    },
    {
      id: 'wf_smb',
      mountId: 'm_smb',
      folderPath: '//192.168.1.6/FLAC-Archive/Classical',
      displayName: 'FLAC-Archive / Classical',
      scanMode: 'manual',
      isEnabled: true,
      lastScannedTimestamp: '2026-12-24T13:00:00Z',
      trackCount: 130,
    },
  ]

  const html = renderToStaticMarkup(
    createElement(StorageManagerModal, {
      isOpen: true,
      onClose: () => {},
      mounts: [],
      watchedFolders,
      totalTracksCount: 303,
      activeEngineLabel: 'Local Playback Engine',
      onRefreshLibrary: () => {},
      onTriggerScan: () => {},
      onToggleMountLock: () => {},
      onToggleMountStatus: () => {},
      showToast: () => {},
    }),
  )

  // 4 summary cards
  assert.match(html, /Indexed Tracks/i)
  assert.match(html, /Last Scan/i)
  assert.match(html, /Album Enrichment/i)
  assert.match(html, /Artwork &amp; Portraits/i)

  // Unified list controls
  assert.match(html, /Music folders/i)
  assert.match(html, /Manage network connections/i)
  assert.match(html, /Add music folder/i)

  // Collapsed by default (detail panels not rendered)
  assert.doesNotMatch(html, /watched-root-details-wf_local/)
  assert.doesNotMatch(html, /watched-root-details-wf_smb/)
  assert.doesNotMatch(html, /Remove folder/)

  // Sync mode: Auto when idle displayed, no Manual label or toggle button
  assert.match(html, /Auto when idle/)
  assert.doesNotMatch(html, />Manual</)

  // Network badge on SMB-backed path
  assert.match(html, /Online \(Network\)/)
})
