import React, { useEffect, useState } from 'react'
import { AlertTriangle, Plus, Server, Trash2, X } from 'lucide-react'
import type {
  EngineFolderRecord,
  EngineNetworkShareRecord,
  EngineSmbSupportStatus,
} from '../../core/coreProtocol'
import type { EngineClient } from '../../services/engineClient'

export interface NetworkConnectionsModalProps {
  isOpen: boolean
  initialShowAddForm?: boolean
  engineClient: EngineClient
  smbSupport: EngineSmbSupportStatus | null
  smbShares: readonly EngineNetworkShareRecord[]
  folders: readonly EngineFolderRecord[]
  showToast: (msg: string) => void
  onClose: () => void
  onChanged: () => void
  onShareMounted?: (share: EngineNetworkShareRecord) => void
}

function normalizePathSlashes(raw: string): string {
  return raw.replace(/\\/g, '/').replace(/\/+$/, '')
}

export function findDependentFoldersForShare(
  share: EngineNetworkShareRecord,
  folders: readonly EngineFolderRecord[],
): EngineFolderRecord[] {
  const mountNorm = normalizePathSlashes(share.mountPath)
  const uncNorm = normalizePathSlashes(`//${share.server}/${share.share}`)
  return folders.filter((folder) => {
    const folderNorm = normalizePathSlashes(folder.path)
    if (mountNorm && (folderNorm === mountNorm || folderNorm.startsWith(`${mountNorm}/`))) {
      return true
    }
    if (uncNorm && (folderNorm === uncNorm || folderNorm.startsWith(`${uncNorm}/`))) {
      return true
    }
    return false
  })
}

export const NetworkConnectionsModal: React.FC<NetworkConnectionsModalProps> = ({
  isOpen,
  initialShowAddForm = false,
  engineClient,
  smbSupport,
  smbShares,
  folders,
  showToast,
  onClose,
  onChanged,
  onShareMounted,
}) => {
  const [showAddForm, setShowAddForm] = useState(initialShowAddForm)
  const [pendingRemoveShareId, setPendingRemoveShareId] = useState<string | null>(null)
  const [isRemoving, setIsRemoving] = useState(false)

  const [smbServer, setSmbServer] = useState('')
  const [smbShare, setSmbShare] = useState('')
  const [smbUsername, setSmbUsername] = useState('')
  const [smbPassword, setSmbPassword] = useState('')
  const [smbVersion, setSmbVersion] = useState('auto')
  const [smbReadOnly, setSmbReadOnly] = useState(true)
  const [smbDisplayName, setSmbDisplayName] = useState('')
  const [smbError, setSmbError] = useState<string | null>(null)
  const [isMountingSmb, setIsMountingSmb] = useState(false)

  useEffect(() => {
    if (isOpen) {
      setShowAddForm(initialShowAddForm)
      setPendingRemoveShareId(null)
      setSmbError(null)
    }
  }, [isOpen, initialShowAddForm])

  if (!isOpen) return null

  const handleMountSmb = async (e: React.FormEvent) => {
    e.preventDefault()
    if (!smbServer.trim() || !smbShare.trim()) return
    setIsMountingSmb(true)
    setSmbError(null)
    try {
      const mounted = await engineClient.addSmbShare({
        server: smbServer.trim(),
        share: smbShare.trim(),
        username: smbUsername.trim() || undefined,
        password: smbPassword || undefined,
        smbVersion,
        readOnly: smbReadOnly,
        displayName: smbDisplayName.trim() || undefined,
      })
      showToast(`Mounted SMB share "${mounted.displayName}".`)
      setSmbServer('')
      setSmbShare('')
      setSmbUsername('')
      setSmbPassword('')
      setSmbDisplayName('')
      setSmbError(null)
      setShowAddForm(false)
      onChanged()
      onShareMounted?.(mounted)
    } catch (err: any) {
      const msg = err?.message || 'Failed to mount SMB share.'
      setSmbError(msg)
      showToast(msg)
    } finally {
      setIsMountingSmb(false)
    }
  }

  const handleConfirmRemove = async (share: EngineNetworkShareRecord) => {
    setIsRemoving(true)
    try {
      await engineClient.removeSmbShare(share.id)
      showToast(`Unmounted SMB share "${share.displayName}".`)
      setPendingRemoveShareId(null)
      onChanged()
    } catch (err: any) {
      showToast(err?.message || 'Could not remove SMB share.')
    } finally {
      setIsRemoving(false)
    }
  }

  return (
    <div
      className="fixed inset-0 z-[60] flex items-center justify-center p-5 bg-black/65 backdrop-blur-[2px]"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="network-connections-title"
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-[640px] max-h-[82vh] rounded-lg border border-[#4D4637] bg-[#1B1C1E] shadow-2xl flex flex-col text-[#E3E2E4] overflow-hidden"
      >
        {/* Header */}
        <div className="px-6 py-4 border-b border-[#4D4637] bg-[#1B1C1E] flex items-start justify-between gap-4">
          <div className="space-y-1">
            <h2
              id="network-connections-title"
              className="text-[20px] leading-7 font-semibold tracking-[-0.025em] text-[#E3E2E4]"
            >
              Network connections
            </h2>
            <p className="text-[13px] leading-[18px] text-[#D0C5B1]">
              Manage SMB network shares mounted on the Playback Engine.
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close network connections"
            className="w-8 h-8 rounded flex items-center justify-center text-[#D0C5B1] hover:text-[#E3E2E4] hover:bg-[#1F2022] transition-colors cursor-pointer shrink-0"
          >
            <X className="w-5 h-5" />
          </button>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto bg-[#121315] p-6 space-y-5">
          {smbSupport?.supported !== false && !showAddForm && (
            <div className="flex justify-end">
              <button
                type="button"
                onClick={() => setShowAddForm(true)}
                className="px-3.5 py-1.5 rounded bg-[#E6C15A] hover:bg-[#FFDE87] text-[#241A00] text-[13px] leading-[18px] font-semibold flex items-center gap-1.5 transition-colors cursor-pointer"
              >
                <Plus className="w-4 h-4" />
                <span>Add network share</span>
              </button>
            </div>
          )}

          {showAddForm && smbSupport?.supported !== false && (
            <form
              onSubmit={(e) => void handleMountSmb(e)}
              className="rounded-lg border border-[#4D4637] bg-[#1B1C1E] p-4 space-y-3"
            >
              <div className="flex items-center justify-between">
                <h3 className="text-[11px] leading-[14px] font-medium uppercase tracking-[0.05em] text-[#FFDE87]">
                  Add network share
                </h3>
                <button
                  type="button"
                  onClick={() => {
                    setShowAddForm(false)
                    setSmbError(null)
                  }}
                  className="text-[12px] text-[#D0C5B1] hover:text-[#E3E2E4] cursor-pointer"
                >
                  Cancel
                </button>
              </div>
              {smbSupport && !smbSupport.supported && (
                <p className="text-[12px] text-amber-300">
                  {smbSupport.reason ||
                    'Runtime SMB mounting requires root (--user 0:0), CAP_SYS_ADMIN, CAP_DAC_READ_SEARCH, and cifs-utils.'}
                </p>
              )}
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 text-[13px]">
                <input
                  type="text"
                  value={smbServer}
                  onChange={(e) => setSmbServer(e.target.value)}
                  placeholder="Server IP / Hostname (e.g. 192.168.1.10)"
                  required
                  className="rounded border border-[#4D4637] bg-[#121315] px-3 py-2 text-[#E3E2E4] placeholder-[#D0C5B1]/50 font-mono text-[12px] focus:border-[#E6C15A] focus:outline-none"
                />
                <input
                  type="text"
                  value={smbShare}
                  onChange={(e) => setSmbShare(e.target.value)}
                  placeholder="Share Name (e.g. Music/Lossless)"
                  required
                  className="rounded border border-[#4D4637] bg-[#121315] px-3 py-2 text-[#E3E2E4] placeholder-[#D0C5B1]/50 font-mono text-[12px] focus:border-[#E6C15A] focus:outline-none"
                />
                <input
                  type="text"
                  value={smbUsername}
                  onChange={(e) => setSmbUsername(e.target.value)}
                  placeholder="Username (leave blank for guest)"
                  className="rounded border border-[#4D4637] bg-[#121315] px-3 py-2 text-[#E3E2E4] placeholder-[#D0C5B1]/50 text-[12px] focus:border-[#E6C15A] focus:outline-none"
                />
                <input
                  type="password"
                  value={smbPassword}
                  onChange={(e) => setSmbPassword(e.target.value)}
                  placeholder="Password (optional)"
                  className="rounded border border-[#4D4637] bg-[#121315] px-3 py-2 text-[#E3E2E4] placeholder-[#D0C5B1]/50 text-[12px] focus:border-[#E6C15A] focus:outline-none"
                />
                <input
                  type="text"
                  value={smbDisplayName}
                  onChange={(e) => setSmbDisplayName(e.target.value)}
                  placeholder="Display Name (optional)"
                  className="rounded border border-[#4D4637] bg-[#121315] px-3 py-2 text-[#E3E2E4] placeholder-[#D0C5B1]/50 text-[12px] focus:border-[#E6C15A] focus:outline-none"
                />
                <div className="flex items-center gap-3">
                  <select
                    value={smbVersion}
                    onChange={(e) => setSmbVersion(e.target.value)}
                    aria-label="SMB Version"
                    className="rounded border border-[#4D4637] bg-[#121315] px-2.5 py-2 text-[12px] text-[#E3E2E4] focus:border-[#E6C15A] focus:outline-none"
                  >
                    {(smbSupport?.versions ?? ['auto', '3.1.1', '3.0', '2.1', '2.0', '1.0']).map(
                      (v) => (
                        <option key={v} value={v}>
                          SMB {v}
                        </option>
                      ),
                    )}
                  </select>
                  <label className="inline-flex items-center gap-1.5 text-[12px] text-[#D0C5B1] cursor-pointer">
                    <input
                      type="checkbox"
                      checked={smbReadOnly}
                      onChange={(e) => setSmbReadOnly(e.target.checked)}
                      className="rounded border-[#4D4637] bg-[#121315] accent-[#E6C15A]"
                    />
                    <span>Read-Only</span>
                  </label>
                </div>
              </div>
              {smbError && (
                <div className="rounded border border-rose-500/40 bg-rose-950/30 px-3 py-2 text-[12px] font-mono text-rose-200 break-words">
                  {smbError}
                </div>
              )}
              <div className="flex justify-end">
                <button
                  type="submit"
                  disabled={isMountingSmb || !smbServer.trim() || !smbShare.trim()}
                  className="px-4 py-1.5 rounded bg-[#E6C15A] hover:bg-[#FFDE87] disabled:opacity-40 text-[#241A00] font-semibold text-[13px] cursor-pointer"
                >
                  {isMountingSmb ? 'Mounting…' : 'Mount share'}
                </button>
              </div>
            </form>
          )}

          {smbShares.length === 0 ? (
            <div className="rounded-lg border border-dashed border-[#4D4637] bg-[#1B1C1E] p-6 text-center text-[13px] text-[#D0C5B1]">
              No SMB network shares are currently mounted on this Playback Engine.
            </div>
          ) : (
            <div className="rounded-lg border border-[#4D4637] bg-[#1B1C1E] divide-y divide-[#4D4637] overflow-hidden">
              {smbShares.map((share) => {
                const dependentFolders = findDependentFoldersForShare(share, folders)
                const isConfirming = pendingRemoveShareId === share.id
                return (
                  <div key={share.id} className="p-4 space-y-3">
                    <div className="flex items-start justify-between gap-4">
                      <div className="flex items-start gap-3 min-w-0">
                        <Server className="w-[18px] h-[18px] text-[#D0C5B1] shrink-0 mt-0.5" />
                        <div className="min-w-0 space-y-1">
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="text-[14px] leading-5 font-semibold text-[#E3E2E4] truncate">
                              {share.displayName}
                            </span>
                            <span
                              className={`inline-flex items-center gap-1.5 px-2 py-0.5 rounded-[2px] border border-[#4D4637] bg-[#1F2022] text-[11px] leading-[14px] font-medium ${
                                share.mounted ? 'text-[#4ADE80]' : 'text-amber-300'
                              }`}
                            >
                              <span
                                className={`w-1.5 h-1.5 rounded-full ${
                                  share.mounted ? 'bg-[#4ADE80]' : 'bg-amber-400'
                                }`}
                              />
                              <span>{share.mounted ? 'Mounted' : 'Offline'}</span>
                            </span>
                            <span className="text-[11px] font-mono text-[#D0C5B1]">
                              {share.readOnly ? 'ro' : 'rw'}
                              {share.smbVersion ? ` · SMB ${share.smbVersion}` : ''}
                            </span>
                            {dependentFolders.length > 0 && (
                              <span className="px-2 py-0.5 rounded-[2px] border border-[#4D4637] bg-[#1F2022] text-[11px] font-medium text-[#FFDE87]">
                                {dependentFolders.length}{' '}
                                {dependentFolders.length === 1
                                  ? 'library folder'
                                  : 'library folders'}
                              </span>
                            )}
                          </div>
                          <div className="text-[12px] font-mono text-[#D0C5B1] truncate">
                            //{share.server}/{share.share}
                          </div>
                        </div>
                      </div>

                      {!isConfirming && (
                        <button
                          type="button"
                          onClick={() => setPendingRemoveShareId(share.id)}
                          className="px-2.5 py-1 rounded border border-[#4D4637] bg-[#1F2022] hover:bg-rose-500/15 text-[12px] font-medium text-[#FFB4AB] inline-flex items-center gap-1.5 transition-colors cursor-pointer shrink-0"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                          <span>Remove</span>
                        </button>
                      )}
                    </div>

                    {isConfirming && (
                      <div className="rounded border border-amber-500/40 bg-[#564822]/30 p-3 space-y-2.5">
                        <div className="flex items-start gap-2 text-[12px] leading-[18px] text-[#E3E2E4]">
                          <AlertTriangle className="w-4 h-4 text-[#FFDE87] shrink-0 mt-0.5" />
                          <div className="space-y-1">
                            <p>
                              Removing this network mount disconnects dependent library folders
                              without deleting any files.
                            </p>
                            {dependentFolders.length > 0 && (
                              <ul className="list-disc pl-4 text-[#D0C5B1]">
                                {dependentFolders.map((folder) => (
                                  <li key={folder.id} className="font-mono text-[11px]">
                                    {folder.displayName}
                                  </li>
                                ))}
                              </ul>
                            )}
                          </div>
                        </div>
                        <div className="flex items-center justify-end gap-2">
                          <button
                            type="button"
                            disabled={isRemoving}
                            onClick={() => setPendingRemoveShareId(null)}
                            className="px-3 py-1 rounded border border-[#4D4637] bg-[#1F2022] hover:bg-[#292A2C] text-[12px] font-medium text-[#E3E2E4] cursor-pointer"
                          >
                            Cancel
                          </button>
                          <button
                            type="button"
                            disabled={isRemoving}
                            onClick={() => void handleConfirmRemove(share)}
                            className="px-3 py-1 rounded bg-rose-600/80 hover:bg-rose-500 text-[12px] font-semibold text-white cursor-pointer disabled:opacity-50"
                          >
                            {isRemoving ? 'Removing…' : 'Unmount & Remove'}
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                )
              })}
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="px-6 py-3.5 border-t border-[#4D4637] bg-[#1B1C1E] flex justify-end">
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-1.5 rounded border border-[#4D4637] bg-[#1F2022] hover:bg-[#292A2C] text-[13px] font-medium text-[#E3E2E4] cursor-pointer"
          >
            Done
          </button>
        </div>
      </div>
    </div>
  )
}
