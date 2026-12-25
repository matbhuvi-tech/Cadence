import React, { useCallback, useEffect, useState } from 'react'
import {
  ArrowLeft,
  ChevronRight,
  Folder,
  HardDrive,
  Loader2,
  Plus,
  Server,
  X,
} from 'lucide-react'
import type {
  EngineFsEntry,
  EngineNetworkShareRecord,
} from '../../core/coreProtocol'
import type { EngineClient } from '../../services/engineClient'
import {
  formatEngineDisplayName,
  formatEngineDisplayPath,
} from '../../utils/enginePathDisplay'

export interface AddMusicFolderModalProps {
  isOpen: boolean
  engineClient: EngineClient
  smbShares: readonly EngineNetworkShareRecord[]
  smbSupported: boolean
  showToast: (msg: string) => void
  onClose: () => void
  onFolderAdded: () => void
  onOpenAddNetworkShare: () => void
}

function normalizePath(raw: string): string {
  return raw.replace(/\\/g, '/').replace(/\/+$/, '')
}

export const AddMusicFolderModal: React.FC<AddMusicFolderModalProps> = ({
  isOpen,
  engineClient,
  smbShares,
  smbSupported,
  showToast,
  onClose,
  onFolderAdded,
  onOpenAddNetworkShare,
}) => {
  const [localRoots, setLocalRoots] = useState<EngineFsEntry[]>([])
  const [activeSourcePath, setActiveSourcePath] = useState<string | null>(null)
  const [currentPath, setCurrentPath] = useState<string | null>(null)
  const [navStack, setNavStack] = useState<string[]>([])
  const [entries, setEntries] = useState<EngineFsEntry[]>([])
  const [selectedPath, setSelectedPath] = useState<string | null>(null)
  const [isLoadingRoots, setIsLoadingRoots] = useState(false)
  const [isLoadingDir, setIsLoadingDir] = useState(false)
  const [isAdding, setIsAdding] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const browseDir = useCallback(
    async (targetPath: string) => {
      setIsLoadingDir(true)
      setError(null)
      try {
        const res = await engineClient.fsBrowse(targetPath)
        const dirs = (res.entries ?? []).filter((e) => e.isDir)
        setEntries(dirs)
        setCurrentPath(targetPath)
      } catch (err: any) {
        setEntries([])
        setError(err?.message || 'Could not browse Engine folders.')
      } finally {
        setIsLoadingDir(false)
      }
    },
    [engineClient],
  )

  const loadSources = useCallback(async () => {
    setIsLoadingRoots(true)
    setError(null)
    try {
      const res = await engineClient.fsBrowse(undefined)
      const shareMountSet = new Set(
        smbShares.map((s) => normalizePath(s.mountPath)).filter(Boolean),
      )
      const locals = (res.entries ?? []).filter(
        (entry) => entry.isDir && !shareMountSet.has(normalizePath(entry.path)),
      )
      setLocalRoots(locals)

      const firstPath = locals[0]?.path ?? smbShares[0]?.mountPath ?? null
      if (firstPath) {
        setActiveSourcePath((prev) => prev ?? firstPath)
      }
    } catch (err: any) {
      setError(err?.message || 'Could not load Engine storage roots.')
    } finally {
      setIsLoadingRoots(false)
    }
  }, [engineClient, smbShares])

  useEffect(() => {
    if (!isOpen) return
    setNavStack([])
    setSelectedPath(null)
    setCurrentPath(null)
    setEntries([])
    void loadSources()
  }, [isOpen, loadSources])

  useEffect(() => {
    if (!isOpen || !activeSourcePath) return
    setNavStack([])
    setSelectedPath(activeSourcePath)
    void browseDir(activeSourcePath)
  }, [isOpen, activeSourcePath, browseDir])

  if (!isOpen) return null

  const handleSelectSource = (sourcePath: string) => {
    setActiveSourcePath(sourcePath)
    setNavStack([])
    setSelectedPath(sourcePath)
    void browseDir(sourcePath)
  }

  const handleDrillInto = (entry: EngineFsEntry) => {
    if (!entry.readable) return
    if (currentPath) {
      setNavStack((prev) => [...prev, currentPath])
    }
    setSelectedPath(entry.path)
    void browseDir(entry.path)
  }

  const handleGoUp = () => {
    if (navStack.length === 0) return
    const prevPath = navStack[navStack.length - 1]
    setNavStack((prev) => prev.slice(0, -1))
    setSelectedPath(prevPath)
    void browseDir(prevPath)
  }

  const handleAddFolder = async () => {
    if (!selectedPath) return
    setIsAdding(true)
    setError(null)
    try {
      const fallbackName = selectedPath.split(/[/\\]/).filter(Boolean).pop() || selectedPath
      const displayName = formatEngineDisplayName(selectedPath, fallbackName, smbShares)
      const added = await engineClient.addFolder({
        path: selectedPath,
        displayName,
        scanMode: 'auto_idle',
      })
      await engineClient.scanFolders({ folderId: added.id, forceFull: false })
      showToast(`Added "${displayName}" on Engine and queued scan.`)
      onFolderAdded()
      onClose()
    } catch (err: any) {
      const msg = err?.message || 'Failed to add or scan folder on Engine.'
      setError(msg)
      showToast(msg)
    } finally {
      setIsAdding(false)
    }
  }

  const formattedCurrentPath = currentPath
    ? formatEngineDisplayPath(currentPath, smbShares)
    : '—'
  const formattedSelectedPath = selectedPath
    ? formatEngineDisplayPath(selectedPath, smbShares)
    : 'None selected'

  return (
    <div
      className="fixed inset-0 z-[60] flex items-center justify-center p-5 bg-black/65 backdrop-blur-[2px]"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="add-music-folder-title"
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-[720px] rounded-lg border border-[#4D4637] bg-[#1B1C1E] shadow-2xl flex flex-col text-[#E3E2E4] overflow-hidden"
      >
        {/* Header */}
        <div className="px-6 py-4 border-b border-[#4D4637] bg-[#1B1C1E] flex items-start justify-between gap-4">
          <div className="space-y-1">
            <h2
              id="add-music-folder-title"
              className="text-[20px] leading-7 font-semibold tracking-[-0.025em] text-[#E3E2E4]"
            >
              Add music folder
            </h2>
            <p className="text-[13px] leading-[18px] text-[#D0C5B1]">
              Select a folder below to add its music to your Cadence library.
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close add music folder modal"
            className="w-8 h-8 rounded flex items-center justify-center text-[#D0C5B1] hover:text-[#E3E2E4] hover:bg-[#1F2022] transition-colors cursor-pointer shrink-0"
          >
            <X className="w-5 h-5" />
          </button>
        </div>

        {/* Body */}
        <div className="bg-[#121315] p-6 space-y-5">
          <div className="grid grid-cols-1 md:grid-cols-12 gap-5">
            {/* Left 5 cols: Storage sources */}
            <div className="md:col-span-5 space-y-4">
              {/* LOCAL STORAGE */}
              <div className="space-y-1.5">
                <div className="px-1 text-[11px] leading-[14px] font-medium uppercase tracking-[0.05em] text-[#D0C5B1]">
                  Local Storage
                </div>
                <div className="space-y-1">
                  {isLoadingRoots && localRoots.length === 0 ? (
                    <div className="px-3 py-2 text-[12px] text-[#D0C5B1] flex items-center gap-2">
                      <Loader2 className="w-3.5 h-3.5 animate-spin text-[#FFDE87]" />
                      <span>Loading roots…</span>
                    </div>
                  ) : localRoots.length === 0 ? (
                    <div className="px-3 py-2 text-[12px] text-[#D0C5B1]/70">
                      No local roots reported.
                    </div>
                  ) : (
                    localRoots.map((root) => {
                      const isSelected = activeSourcePath === root.path
                      return (
                        <button
                          key={root.path}
                          type="button"
                          onClick={() => handleSelectSource(root.path)}
                          className={`w-full px-3 py-2 rounded border flex items-center justify-between gap-2 text-left transition-colors cursor-pointer ${
                            isSelected
                              ? 'bg-[#1F2022] border-[#E6C15A]'
                              : 'bg-[#1B1C1E] border-[#4D4637]/60 hover:bg-[#1F2022]'
                          }`}
                        >
                          <div className="flex items-center gap-2.5 min-w-0">
                            <HardDrive
                              className={`w-[18px] h-[18px] shrink-0 ${
                                isSelected ? 'text-[#FFDE87]' : 'text-[#D0C5B1]'
                              }`}
                            />
                            <span className="text-[13px] leading-[18px] font-medium text-[#E3E2E4] truncate">
                              {root.name || root.path}
                            </span>
                          </div>
                          <span className="text-[11px] leading-[14px] font-medium text-[#D0C5B1] shrink-0">
                            Local
                          </span>
                        </button>
                      )
                    })
                  )}
                </div>
              </div>

              {/* NETWORK CONNECTIONS */}
              <div className="space-y-1.5">
                <div className="px-1 text-[11px] leading-[14px] font-medium uppercase tracking-[0.05em] text-[#D0C5B1]">
                  Network Connections
                </div>
                <div className="space-y-1">
                  {smbShares.length === 0 ? (
                    <div className="px-3 py-2 text-[12px] text-[#D0C5B1]/70">
                      No network shares mounted.
                    </div>
                  ) : (
                    smbShares.map((share) => {
                      const isSelected = activeSourcePath === share.mountPath
                      return (
                        <button
                          key={share.id}
                          type="button"
                          onClick={() => handleSelectSource(share.mountPath)}
                          className={`w-full px-3 py-2 rounded border flex items-center gap-2.5 text-left transition-colors cursor-pointer ${
                            isSelected
                              ? 'bg-[#1F2022] border-[#E6C15A]'
                              : 'bg-[#1B1C1E] border-[#4D4637]/60 hover:bg-[#1F2022]'
                          }`}
                        >
                          <Server
                            className={`w-[18px] h-[18px] shrink-0 ${
                              isSelected ? 'text-[#FFDE87]' : 'text-[#D0C5B1]'
                            }`}
                          />
                          <div className="min-w-0 flex-1">
                            <div className="text-[13px] leading-[18px] font-medium text-[#E3E2E4] truncate">
                              {share.displayName || `${share.server}/${share.share}`}
                            </div>
                            <div
                              className={`text-[11px] leading-[14px] font-medium ${
                                share.mounted ? 'text-[#4ADE80]' : 'text-amber-300'
                              }`}
                            >
                              {share.mounted ? 'Mounted' : 'Offline'}
                            </div>
                          </div>
                        </button>
                      )
                    })
                  )}
                </div>

                {smbSupported && (
                  <button
                    type="button"
                    onClick={onOpenAddNetworkShare}
                    className="mt-1 px-1 py-1 inline-flex items-center gap-1.5 text-[12px] leading-4 font-medium text-[#FFDE87] hover:underline cursor-pointer"
                  >
                    <Plus className="w-4 h-4" />
                    <span>Add network share</span>
                  </button>
                )}
              </div>
            </div>

            {/* Right 7 cols: Directory browser */}
            <div className="md:col-span-7 rounded-lg border border-[#4D4637] bg-[#1B1C1E] flex flex-col min-h-[268px] max-h-[320px] overflow-hidden">
              <div className="px-3.5 py-2.5 bg-[#1F2022] border-b border-[#4D4637] flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 min-w-0">
                  {navStack.length > 0 && (
                    <button
                      type="button"
                      onClick={handleGoUp}
                      aria-label="Go to parent folder"
                      className="p-0.5 rounded text-[#D0C5B1] hover:text-[#E3E2E4] hover:bg-[#292A2C] cursor-pointer shrink-0"
                    >
                      <ArrowLeft className="w-4 h-4" />
                    </button>
                  )}
                  <Folder className="w-4 h-4 text-[#FFDE87] shrink-0" />
                  <span
                    className="font-mono text-[12px] leading-4 text-[#E3E2E4] truncate"
                    title={formattedCurrentPath}
                  >
                    {formattedCurrentPath}
                  </span>
                </div>
                <span className="text-[11px] leading-[14px] font-medium text-[#D0C5B1] shrink-0">
                  {entries.length} {entries.length === 1 ? 'folder' : 'folders'}
                </span>
              </div>

              {error && (
                <div className="px-3.5 py-2 bg-rose-950/30 border-b border-rose-500/30 text-[12px] text-rose-200">
                  {error}
                </div>
              )}

              <div className="flex-1 overflow-y-auto divide-y divide-[#4D4637]/60">
                {isLoadingDir ? (
                  <div className="h-full min-h-[180px] flex items-center justify-center gap-2 text-[12px] text-[#D0C5B1]">
                    <Loader2 className="w-4 h-4 animate-spin text-[#FFDE87]" />
                    <span>Loading folders…</span>
                  </div>
                ) : entries.length === 0 ? (
                  <div className="h-full min-h-[180px] flex items-center justify-center px-4 text-center text-[12px] text-[#D0C5B1]">
                    No subfolders here. You can add the current folder below.
                  </div>
                ) : (
                  entries.map((entry) => {
                    const isSelected = selectedPath === entry.path
                    const displayName = formatEngineDisplayName(
                      entry.path,
                      entry.name || entry.path,
                      smbShares,
                    )
                    return (
                      <div
                        key={entry.path}
                        className={`flex items-center justify-between gap-2 px-3.5 py-2.5 transition-colors ${
                          isSelected
                            ? 'bg-[#1F2022]/80 border-l-2 border-l-[#E6C15A]'
                            : 'hover:bg-[#1F2022]/40'
                        }`}
                      >
                        <button
                          type="button"
                          disabled={!entry.readable}
                          onClick={() => setSelectedPath(entry.path)}
                          onDoubleClick={() => handleDrillInto(entry)}
                          className="flex items-center gap-2.5 min-w-0 flex-1 text-left cursor-pointer disabled:opacity-45"
                        >
                          <Folder
                            className={`w-[18px] h-[18px] shrink-0 ${
                              isSelected ? 'text-[#FFDE87]' : 'text-[#D0C5B1]'
                            }`}
                          />
                          <span className="font-mono text-[13px] leading-[18px] text-[#E3E2E4] truncate">
                            {displayName}
                          </span>
                        </button>

                        <div className="flex items-center gap-2 shrink-0">
                          {entry.isWatched && (
                            <span className="px-2 py-0.5 rounded-[2px] border border-[#4D4637] bg-[#1F2022] text-[10px] font-medium text-[#4ADE80]">
                              Watched
                            </span>
                          )}
                          <button
                            type="button"
                            disabled={!entry.readable}
                            onClick={() => handleDrillInto(entry)}
                            aria-label={`Open ${displayName}`}
                            className={`p-0.5 rounded cursor-pointer disabled:opacity-40 ${
                              isSelected
                                ? 'text-[#FFDE87] hover:bg-[#292A2C]'
                                : 'text-[#D0C5B1] hover:text-[#E3E2E4] hover:bg-[#292A2C]'
                            }`}
                          >
                            <ChevronRight className="w-[18px] h-[18px]" />
                          </button>
                        </div>
                      </div>
                    )
                  })
                )}
              </div>
            </div>
          </div>

          {/* SELECTED PATH bar */}
          <div className="rounded border border-[#4D4637] bg-[#1B1C1E] px-3.5 py-2.5 flex items-center justify-between gap-4">
            <span className="text-[11px] leading-[14px] font-medium uppercase tracking-[0.05em] text-[#D0C5B1] shrink-0">
              Selected Path
            </span>
            <span
              className="font-mono text-[12px] leading-4 text-[#FFDE87] truncate"
              title={formattedSelectedPath}
            >
              {formattedSelectedPath}
            </span>
          </div>
        </div>

        {/* Footer */}
        <div className="px-6 py-4 border-t border-[#4D4637] bg-[#1B1C1E] flex items-center justify-end gap-2.5">
          <button
            type="button"
            onClick={onClose}
            className="px-3.5 py-1.5 rounded border border-[#4D4637] bg-[#1F2022] hover:bg-[#292A2C] text-[13px] leading-[18px] font-medium text-[#E3E2E4] cursor-pointer"
          >
            Cancel
          </button>
          <button
            type="button"
            disabled={!selectedPath || isAdding}
            onClick={() => void handleAddFolder()}
            className="px-4 py-1.5 rounded bg-[#E6C15A] hover:bg-[#FFDE87] disabled:opacity-40 text-[13px] leading-[18px] font-semibold text-[#241A00] cursor-pointer disabled:cursor-not-allowed"
          >
            {isAdding ? 'Adding…' : 'Add folder'}
          </button>
        </div>
      </div>
    </div>
  )
}
