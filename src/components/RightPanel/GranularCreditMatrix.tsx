import React, { useState, useMemo, useEffect, useRef } from 'react'
import {
  Users2,
  Plus,
  ExternalLink,
  Check,
  Copy,
  Film,
  Sparkles,
  RefreshCw,
} from 'lucide-react'
import { Track, Credit, CreditRole } from '../../core/types'
import { splitMultiArtistCredits, canonicalizeComposer } from '../../core/taxonomyUtils'
import { acoustIdService } from '../../services/acoustidService'
import { ambientCurationService } from '../../services/ambientCurationService'
import { tauriBridge } from '../../services/tauriBridge'
import { useOptionalAudioPlayer } from '../../context/AudioPlayerContext'

export const DEFERRED_FINGERPRINT_MESSAGE =
  'Fingerprinting deferred while audio is playing or cooling down.'

async function isTransportIdleForFingerprinting(): Promise<boolean> {
  const ambientState = ambientCurationService.getState().state
  if (ambientState === 'paused_playback' || ambientState === 'cooldown') {
    return false
  }
  const status = await tauriBridge.getPlaybackStatus().catch(() => null)
  return !(status?.isPlaying || status?.isPaused || status?.playbackState === 'Loading')
}

interface GranularCreditMatrixProps {
  track: Track
  onAddCredit: (credit: Credit) => void
  isPlaybackActive?: boolean
}

interface DisplayCredit {
  id: string
  name: string
  roles: string[]
  detail?: string
  isManual?: boolean
}

export const GranularCreditMatrix: React.FC<GranularCreditMatrixProps> = ({
  track,
  onAddCredit,
  isPlaybackActive = false,
}) => {
  const audio = useOptionalAudioPlayer()
  const [isAmbientDeferred, setIsAmbientDeferred] = useState<boolean>(() => {
    const state = ambientCurationService.getState().state
    return state === 'cooldown' || state === 'paused_playback'
  })

  useEffect(() => {
    return ambientCurationService.subscribe((next) => {
      const deferred = next.state === 'cooldown' || next.state === 'paused_playback'
      setIsAmbientDeferred((prev) => (prev === deferred ? prev : deferred))
    })
  }, [])

  const isPlaybackBusy = Boolean(
    isPlaybackActive ||
      audio?.isPlaying ||
      audio?.isPaused ||
      audio?.isLoadingTrack ||
      isAmbientDeferred
  )

  const [isAdding, setIsAdding] = useState(false)
  const [newPersonName, setNewPersonName] = useState('')
  const [newRole, setNewRole] = useState<CreditRole>('recording_engineer')
  const [newDetail, setNewDetail] = useState('')
  const [copiedField, setCopiedField] = useState<string | null>(null)
  const [isResolvingAcoustId, setIsResolvingAcoustId] = useState(false)
  const [acoustIdResult, setAcoustIdResult] = useState<string | null>(null)
  const [liveFingerprint, setLiveFingerprint] = useState<string | null>(null)
  const [resolvedMbid, setResolvedMbid] = useState<string | null>(null)
  const [resolvedOrigin, setResolvedOrigin] = useState<{ title: string; year?: number; isMaster?: boolean } | null>(null)
  const resolveAbortRef = useRef<AbortController | null>(null)

  // Abort in-flight network verification immediately if playback or cooldown engages
  useEffect(() => {
    if (isPlaybackBusy && resolveAbortRef.current) {
      resolveAbortRef.current.abort()
      resolveAbortRef.current = null
    }
  }, [isPlaybackBusy])

  // Reset transient verification state when selecting a different track (prevents state bleed)
  useEffect(() => {
    resolveAbortRef.current?.abort()
    resolveAbortRef.current = null
    setIsResolvingAcoustId(false)
    setAcoustIdResult(null)
    setLiveFingerprint(null)
    setResolvedMbid(null)
    setResolvedOrigin(null)
    setCopiedField(null)
    setIsAdding(false)
    return () => {
      resolveAbortRef.current?.abort()
      resolveAbortRef.current = null
    }
  }, [track.id])

  const targetRelease =
    track.releaseTitle ||
    (track as any).albumTitle ||
    (track as any).album ||
    track.folderName ||
    ''

  // Check SQLite cache on track selection if not already resolved in track object
  useEffect(() => {
    let isCancelled = false
    const checkCache = async () => {
      if (track.originalAlbum) return

      let fp = track.acoustidFingerprint || track.acousticFingerprint
      if (!fp) {
        // Audiophile Guard: never compute audio fingerprints on disk while playback/cooldown is active
        if (isPlaybackBusy) return
        const idle = await isTransportIdleForFingerprinting()
        if (!idle || isCancelled) return

        const fpResult = await tauriBridge.getTrackFingerprint(track.id)
        if (isCancelled) return
        if (fpResult && fpResult[0]) {
          fp = fpResult[0]
          track.acoustidFingerprint = fp
        }
      }

      if (fp && !fp.startsWith('ERROR')) {
        try {
          const cached = await tauriBridge.dbGetCachedAcoustid(fp)
          if (cached && !isCancelled) {
            const [mbid, canonicalTitle, canonicalYear] = cached
            if (canonicalTitle) {
              const isMaster = Boolean(
                targetRelease &&
                canonicalTitle.toLowerCase().trim() === targetRelease.toLowerCase().trim()
              )
              track.originalAlbum = canonicalTitle
              track.originalYear = canonicalYear || undefined
              track.musicbrainzRecordingId = mbid || undefined
              if (mbid) {
                track.recordingId = mbid
              }
              setResolvedOrigin({
                title: canonicalTitle,
                year: canonicalYear || undefined,
                isMaster,
              })
              if (mbid) setResolvedMbid(mbid)
            }
          }
        } catch (e) {
          console.warn('[CreditMatrix] Failed to read cached provenance:', e)
        }
      }
    }
    checkCache()
    return () => {
      isCancelled = true
    }
  }, [
    track.id,
    track.acoustidFingerprint,
    track.acousticFingerprint,
    track.originalAlbum,
    targetRelease,
    isPlaybackBusy,
  ])

  // Derive effective origin from local state or SQLite track metadata
  const effectiveOrigin = useMemo(() => {
    if (resolvedOrigin) return resolvedOrigin
    if (track.originalAlbum) {
      const isMaster = Boolean(
        targetRelease &&
        track.originalAlbum.toLowerCase().trim() === targetRelease.toLowerCase().trim()
      )
      return {
        title: track.originalAlbum,
        year: track.originalYear,
        isMaster,
      }
    }
    if (track.canonicalAlbumTitle) {
      const isMaster = Boolean(
        targetRelease &&
        track.canonicalAlbumTitle.toLowerCase().trim() === targetRelease.toLowerCase().trim()
      )
      return {
        title: track.canonicalAlbumTitle,
        year: track.canonicalReleaseYear,
        isMaster,
      }
    }
    return null
  }, [
    resolvedOrigin,
    track.originalAlbum,
    track.originalYear,
    track.canonicalAlbumTitle,
    track.canonicalReleaseYear,
    targetRelease,
  ])

  const handleAcousticResolve = async () => {
    if (isPlaybackBusy) {
      setAcoustIdResult(DEFERRED_FINGERPRINT_MESSAGE)
      return
    }

    setIsResolvingAcoustId(true)
    setAcoustIdResult(null)
    const controller = new AbortController()
    resolveAbortRef.current?.abort()
    resolveAbortRef.current = controller

    try {
      const idle = await isTransportIdleForFingerprinting()
      if (!idle || controller.signal.aborted) {
        setAcoustIdResult(DEFERRED_FINGERPRINT_MESSAGE)
        return
      }

      const res = await acoustIdService.resolveTrackProvenance(track, true, controller.signal)
      if (controller.signal.aborted) {
        setAcoustIdResult(DEFERRED_FINGERPRINT_MESSAGE)
        return
      }
      if (!res) {
        const stillIdle = await isTransportIdleForFingerprinting()
        setAcoustIdResult(stillIdle ? 'No match' : DEFERRED_FINGERPRINT_MESSAGE)
        return
      }

      if (res.fingerprint && !res.fingerprint.startsWith('ERROR')) {
        setLiveFingerprint(res.fingerprint)
        track.acoustidFingerprint = res.fingerprint
      }
      if (res.mbid) {
        setResolvedMbid(res.mbid)
        track.musicbrainzRecordingId = res.mbid
        track.recordingId = res.mbid
      }
      if (res.canonicalTitle) {
        track.originalAlbum = res.canonicalTitle
        track.originalYear = res.canonicalYear

        const isMaster =
          res.isCurrentAlbumMaster ||
          Boolean(
            targetRelease &&
            res.canonicalTitle.toLowerCase().trim() === targetRelease.toLowerCase().trim()
          )

        setResolvedOrigin({
          title: res.canonicalTitle,
          year: res.canonicalYear,
          isMaster,
        })

        if (isMaster) {
          setAcoustIdResult(`Master: ${res.canonicalTitle}${res.canonicalYear ? ` (${res.canonicalYear})` : ''}`)
        } else {
          setAcoustIdResult(`From: ${res.canonicalTitle}${res.canonicalYear ? ` (${res.canonicalYear})` : ''}`)
        }
      } else {
        setAcoustIdResult('No match')
      }
    } catch {
      setAcoustIdResult(controller.signal.aborted ? DEFERRED_FINGERPRINT_MESSAGE : 'Failed')
    } finally {
      if (resolveAbortRef.current === controller) {
        resolveAbortRef.current = null
      }
      setIsResolvingAcoustId(false)
    }
  }

  const handleCopy = (key: string, text: string) => {
    if (navigator?.clipboard) {
      navigator.clipboard.writeText(text)
      setCopiedField(key)
      setTimeout(() => setCopiedField(null), 1500)
    }
  }

  const handleSave = () => {
    if (!newPersonName.trim()) return
    onAddCredit({
      personId: `p-${Date.now()}`,
      personName: newPersonName.trim(),
      role: newRole,
      instrumentOrDetail: newDetail.trim() || undefined,
    })
    setNewPersonName('')
    setNewDetail('')
    setIsAdding(false)
  }

  const getMusicBrainzUrl = () => {
    const activeMbid = resolvedMbid || track.recordingId
    if (activeMbid && /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(activeMbid)) {
      return `https://musicbrainz.org/recording/${activeMbid}`
    }
    const queryParts = [track.title, track.artistCredit || track.composerName].filter(Boolean)
    return `https://musicbrainz.org/search?type=recording&query=${encodeURIComponent(queryParts.join(' '))}`
  }

  const getInitials = (name: string): string => {
    const parts = name.trim().split(/\s+/).filter(Boolean)
    if (parts.length === 0) return '?'
    if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase()
    return (parts[0][0] + parts[parts.length - 1][0]).toUpperCase()
  }

  // Deduplicate and group composer + multi-artist performers + manual credits (Guardrail 1)
  const displayCredits = useMemo((): DisplayCredit[] => {
    const map = new Map<string, DisplayCredit>()

    // 1. Canonical Composer
    if (track.composerName && track.composerName.trim()) {
      const canonical = canonicalizeComposer(track.composerName)
      const name = canonical.canonicalName || track.composerName.trim()
      const normKey = name.toLowerCase().replace(/[^a-z0-9]/g, '')
      map.set(normKey, {
        id: `composer-${normKey}`,
        name,
        roles: ['Composer'],
      })
    }

    // 2. Split multi-artist performer credits
    if (track.artistCredit && track.artistCredit.trim()) {
      const splitPerformers = splitMultiArtistCredits(track.artistCredit, 'Performer')
      for (const p of splitPerformers) {
        const normKey = p.name.toLowerCase().replace(/[^a-z0-9]/g, '')
        const existing = map.get(normKey)
        if (existing) {
          if (!existing.roles.includes(p.role)) {
            existing.roles.push(p.role)
          }
        } else {
          map.set(normKey, {
            id: `performer-${normKey}`,
            name: p.name,
            roles: [p.role],
          })
        }
      }
    }

    // 3. User manual assigned credits from track.credits
    if (track.credits && track.credits.length > 0) {
      for (const c of track.credits) {
        const normKey = c.personName.toLowerCase().replace(/[^a-z0-9]/g, '')
        const roleLabel = c.role.replace(/_/g, ' ')
        const formattedRole = roleLabel.charAt(0).toUpperCase() + roleLabel.slice(1)
        const existing = map.get(normKey)
        if (existing) {
          if (!existing.roles.includes(formattedRole)) {
            existing.roles.push(formattedRole)
          }
          if (c.instrumentOrDetail) {
            existing.detail = c.instrumentOrDetail
          }
          existing.isManual = true
        } else {
          map.set(normKey, {
            id: c.personId,
            name: c.personName,
            roles: [formattedRole],
            detail: c.instrumentOrDetail,
            isManual: true,
          })
        }
      }
    }

    return Array.from(map.values())
  }, [track.composerName, track.artistCredit, track.credits])

  const acoustIdHash =
    liveFingerprint || track.acoustidFingerprint || track.acousticFingerprint || 'Uncalculated'

  return (
    <div
      data-tutorial-id="credits-matrix-container"
      data-testid="credits-matrix-container"
      className="flex flex-col gap-3.5 p-4 h-full overflow-y-auto text-left select-none"
    >
      {/* Header Row: Clean Single Line with Sleek Add Credit Pill */}
      <div className="flex items-center justify-between pb-2 border-b border-white/[0.06]">
        <div className="flex items-center gap-2">
          <Users2 className="w-4 h-4 text-[#D4AF37]" />
          <span className="text-xs font-semibold uppercase tracking-wider text-[#8E8E93]">
            Granular Credits
          </span>
        </div>
        <button
          onClick={() => setIsAdding(!isAdding)}
          className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-white/[0.06] hover:bg-white/[0.1] border border-white/[0.08] text-xs font-medium text-[#F5F5F7] transition-colors cursor-pointer"
          title="Add custom contributor role"
        >
          <Plus className="w-3.5 h-3.5 text-[#D4AF37]" />
          <span>Add Credit</span>
        </button>
      </div>

      {/* Original Soundtrack Provenance Banner (Compilation Tracks) */}
      {track.canonicalAlbumTitle && !track.isCanonicalAlbumTrack && (
        <div className="p-3 rounded-xl bg-gradient-to-r from-cyan-950/40 via-cyan-900/20 to-indigo-950/30 border border-cyan-500/25 flex flex-col gap-1.5 shadow-sm">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-1.5 text-[10px] font-mono uppercase tracking-wider text-cyan-400 font-semibold">
              <Film className="w-3.5 h-3.5 text-cyan-400" />
              <span>Original Soundtrack Provenance</span>
            </div>
            <button
              onClick={() => {
                window.dispatchEvent(
                  new CustomEvent('cadence:open-compilation-provenance', {
                    detail: { releaseId: track.releaseId },
                  })
                )
              }}
              className="text-[10px] text-cyan-300 hover:text-white flex items-center gap-1 cursor-pointer font-medium hover:underline"
              title="Resolve all tracks on this album with Gemini AI"
            >
              <Sparkles className="w-3 h-3 text-cyan-400" />
              <span>Batch AI</span>
            </button>
          </div>
          <div className="flex items-baseline justify-between gap-2">
            <span className="text-xs font-semibold text-cyan-100 break-words leading-tight" title={`Canonical Source: ${track.canonicalAlbumTitle}`}>
              {track.canonicalAlbumTitle}
            </span>
            {track.canonicalReleaseYear ? (
              <span className="text-[10px] font-mono text-cyan-300/80 shrink-0">
                ({track.canonicalReleaseYear})
              </span>
            ) : (
              <span className="text-[9px] font-mono text-cyan-400/60 shrink-0 px-1.5 py-0.2 rounded bg-cyan-500/10 border border-cyan-500/20">
                External Master
              </span>
            )}
          </div>
          <p className="text-[10px] text-cyan-300/70 leading-relaxed font-sans">
            {track.canonicalReleaseId
              ? 'Linked from compilation recording to canonical movie soundtrack in your library.'
              : 'Identified canonical movie soundtrack source (not yet in local library).'}
          </p>
        </div>
      )}

      {/* Add Credit Form */}
      {isAdding && (
        <div className="p-3 rounded-xl bg-[#16171B] border border-white/[0.08] flex flex-col gap-2.5 text-left text-xs shadow-md">
          <span className="font-semibold text-white">Add Entity-Level Role</span>
          <div className="grid grid-cols-2 gap-2">
            <input
              type="text"
              placeholder="Person / Entity Name"
              value={newPersonName}
              onChange={(e) => setNewPersonName(e.target.value)}
              className="bg-[#0C0D10] border border-white/[0.1] rounded-lg px-2.5 py-1.5 text-xs text-white focus:outline-none focus:border-[#D4AF37]"
            />
            <select
              value={newRole}
              onChange={(e) => setNewRole(e.target.value as CreditRole)}
              className="bg-[#0C0D10] border border-white/[0.1] rounded-lg px-2.5 py-1.5 text-xs text-white focus:outline-none focus:border-[#D4AF37]"
            >
              <option value="composer">Composer</option>
              <option value="conductor">Conductor</option>
              <option value="soloist">Soloist</option>
              <option value="arranger">Arranger</option>
              <option value="ensemble">Ensemble</option>
              <option value="recording_engineer">Recording Engineer</option>
              <option value="mastering_engineer">Mastering Engineer</option>
              <option value="producer">Producer</option>
              <option value="lyricist">Lyricist</option>
            </select>
          </div>
          <input
            type="text"
            placeholder="Instrument / Detail (e.g. Cello, Balance Tonmeister)"
            value={newDetail}
            onChange={(e) => setNewDetail(e.target.value)}
            className="bg-[#0C0D10] border border-white/[0.1] rounded-lg px-2.5 py-1.5 text-xs text-white focus:outline-none focus:border-[#D4AF37]"
          />
          <div className="flex justify-end gap-2 mt-1">
            <button
              onClick={() => setIsAdding(false)}
              className="px-2.5 py-1 rounded text-xs text-[#8E8E93] hover:text-white cursor-pointer"
            >
              Cancel
            </button>
            <button
              onClick={handleSave}
              className="px-3 py-1 rounded-md bg-[#D4AF37] text-[#0C0D10] font-semibold text-xs hover:bg-[#E0BC46] cursor-pointer shadow"
            >
              Save Credit
            </button>
          </div>
        </div>
      )}

      {/* Auto-Populated Relational Entity Cards (Apple HIG Inset Rows) */}
      <div className="flex flex-col gap-2">
        {displayCredits.length === 0 ? (
          <div className="text-xs text-[#636366] italic p-3 text-center bg-white/[0.02] rounded-xl border border-white/[0.04]">
            No credits detected or assigned.
          </div>
        ) : (
          displayCredits.map((credit) => (
            <div
              key={credit.id}
              className="flex items-center justify-between p-2.5 rounded-xl bg-[#16171B] border border-white/[0.06] hover:border-white/[0.12] transition-all gap-2"
            >
              <div className="flex items-center gap-2.5 min-w-0">
                <div className="w-7 h-7 rounded-full bg-white/[0.06] ring-1 ring-white/10 flex items-center justify-center text-[10px] font-serif font-bold text-[#D4AF37] shrink-0">
                  {getInitials(credit.name)}
                </div>
                <div className="flex flex-col truncate min-w-0">
                  <span className="text-xs font-medium text-[#F5F5F7] truncate">{credit.name}</span>
                  {credit.detail && (
                    <span className="text-[10px] text-[#8E8E93] truncate">{credit.detail}</span>
                  )}
                </div>
              </div>

              <div className="flex items-center gap-1 shrink-0 flex-wrap justify-end">
                {credit.roles.map((r, rIdx) => (
                  <span
                    key={rIdx}
                    className="text-[9px] font-mono uppercase tracking-wider px-2 py-0.5 rounded bg-[#D4AF37]/15 text-[#D4AF37] border border-[#D4AF37]/30 font-semibold"
                  >
                    {r}
                  </span>
                ))}
              </div>
            </div>
          ))
        )}
      </div>

      {/* Linked Canonical Entities & Authority Records */}
      <div className="mt-1 p-3.5 rounded-xl bg-[#121316] border border-white/[0.06] text-left text-xs shadow-sm flex flex-col gap-3">
        {/* Section Header */}
        <div className="flex items-center justify-between pb-1.5 border-b border-white/[0.04]">
          <span className="text-[10px] font-mono text-[#8E8E93] uppercase font-semibold">
            Authority Entity Records
          </span>
          {effectiveOrigin && (
            <span className={`text-[9px] font-mono font-medium px-2 py-0.5 rounded border ${
              effectiveOrigin.isMaster
                ? 'bg-emerald-500/10 text-emerald-400 border-emerald-500/25'
                : 'bg-cyan-500/10 text-cyan-400 border-cyan-500/25'
            }`}>
              {effectiveOrigin.isMaster ? 'Canonical Master' : 'Soundtrack Origin'}
            </span>
          )}
        </div>

        <div className="flex flex-col gap-2.5">
          {/* 1. Composer Entity */}
          <div className="flex items-baseline justify-between text-[#8E8E93] gap-2 pb-1.5 border-b border-white/[0.04]">
            <span className="shrink-0 text-[11px]">Composer Entity</span>
            <span className="text-[#F5F5F7] font-medium text-right break-words text-xs">
              {track.composerName || 'Not Cataloged'}
            </span>
          </div>

          {/* 2. Acoustic Origin Verification Card (No Truncation - Full User Agency) */}
          <div className="p-3 rounded-xl bg-white/[0.02] border border-white/[0.06] flex flex-col gap-2">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-1.5 text-[#8E8E93]">
                <Sparkles className="w-3.5 h-3.5 text-cyan-400 shrink-0" />
                <span className="font-semibold text-xs text-[#D1D1D6]">Acoustic Origin</span>
              </div>
              <button
                onClick={handleAcousticResolve}
                disabled={isResolvingAcoustId}
                className="px-2.5 py-1 rounded-lg bg-cyan-500/10 hover:bg-cyan-500/20 border border-cyan-500/25 text-[11px] font-medium text-cyan-300 hover:text-cyan-200 transition-colors flex items-center gap-1.5 cursor-pointer disabled:opacity-50 shrink-0"
                title="Verify acoustic origin via MusicBrainz & AcoustID"
              >
                {isResolvingAcoustId ? (
                  <>
                    <RefreshCw className="w-3 h-3 animate-spin" />
                    <span>Verifying...</span>
                  </>
                ) : (
                  <span>{effectiveOrigin ? 'Re-verify' : 'Verify'}</span>
                )}
              </button>
            </div>

            {/* Full Readable Match Details */}
            {effectiveOrigin ? (
              <div className="flex flex-col gap-1.5 pt-1.5 border-t border-white/[0.04]">
                <div className="flex items-start justify-between gap-2">
                  <span className="text-xs font-semibold text-cyan-200 break-words leading-snug">
                    {effectiveOrigin.title}
                  </span>
                  {effectiveOrigin.year && (
                    <span className="text-[10px] font-mono text-cyan-400/90 px-1.5 py-0.5 rounded bg-cyan-500/10 shrink-0 border border-cyan-500/20 font-medium">
                      {effectiveOrigin.year}
                    </span>
                  )}
                </div>
                <p className="text-[10px] text-[#8E8E93] leading-normal font-sans">
                  {effectiveOrigin.isMaster
                    ? 'Confirmed primary master recording for this release.'
                    : 'Acoustically resolved to canonical movie soundtrack release.'}
                </p>
              </div>
            ) : acoustIdResult === DEFERRED_FINGERPRINT_MESSAGE ? null : acoustIdResult === 'No match' ? (
              <div className="pt-1.5 border-t border-white/[0.04]">
                <p className="text-[10px] text-amber-400/90 leading-normal">
                  No matching master recording found in MusicBrainz or AcoustID.
                </p>
              </div>
            ) : acoustIdResult === 'Failed' ? (
              <div className="pt-1.5 border-t border-white/[0.04]">
                <p className="text-[10px] text-rose-400/90 leading-normal">
                  Verification request failed. Check network connection.
                </p>
              </div>
            ) : (
              <p className="text-[10px] text-[#8E8E93]/80 leading-normal">
                Click Verify to match acoustic origin against MusicBrainz & AcoustID master catalog.
              </p>
            )}

            {acoustIdResult === DEFERRED_FINGERPRINT_MESSAGE && (
              <div role="status" className="pt-1.5 border-t border-white/[0.04]">
                <p className="text-[10px] text-amber-400/90 leading-normal">
                  {DEFERRED_FINGERPRINT_MESSAGE}
                </p>
              </div>
            )}

            {/* If unverified or compilation, offer AI compilation resolver */}
            {(!effectiveOrigin || Boolean(track.isCompilation)) && (
              <button
                onClick={() => {
                  window.dispatchEvent(
                    new CustomEvent('cadence:open-compilation-provenance', {
                      detail: { releaseId: track.releaseId },
                    })
                  )
                }}
                className="mt-1.5 flex items-center justify-center gap-1.5 py-1 px-2 rounded-lg bg-cyan-500/10 hover:bg-cyan-500/20 border border-cyan-500/25 text-[10px] font-medium text-cyan-300 hover:text-cyan-200 transition-colors cursor-pointer w-full"
                title="Identify original movie soundtracks for all tracks in this album with Gemini AI"
              >
                <Sparkles className="w-3 h-3 text-cyan-400" />
                <span>Identify Soundtracks with AI</span>
              </button>
            )}
          </div>

          {/* 3. AcoustID Hash (Inspectable & Copyable Single-Line Pill) */}
          <div className="flex items-center justify-between gap-2 p-2 rounded-lg bg-black/40 border border-white/[0.05]">
            <div className="flex items-center gap-1.5 min-w-0">
              <span className="text-[10px] text-[#8E8E93] shrink-0 font-medium">AcoustID:</span>
              <span
                className="text-[10px] font-mono text-[#A1A1AA] truncate"
                title={acoustIdHash !== 'Uncalculated' ? acoustIdHash : undefined}
              >
                {acoustIdHash && acoustIdHash !== 'Uncalculated' && !acoustIdHash.startsWith('Pending')
                  ? `${acoustIdHash.slice(0, 8)}...${acoustIdHash.slice(-4)}`
                  : 'Pending background calculation'}
              </span>
            </div>
            {acoustIdHash && acoustIdHash !== 'Uncalculated' && !acoustIdHash.startsWith('Pending') && (
              <button
                onClick={() => handleCopy('acoustid', acoustIdHash)}
                title="Copy full AcoustID Chromaprint Hash"
                className="flex items-center gap-1 px-1.5 py-0.5 rounded hover:bg-white/[0.08] text-[10px] text-[#8E8E93] hover:text-[#EDEDED] transition-colors cursor-pointer shrink-0"
              >
                {copiedField === 'acoustid' ? (
                  <>
                    <Check className="w-3 h-3 text-[#10B981]" />
                    <span className="text-[#10B981]">Copied</span>
                  </>
                ) : (
                  <>
                    <Copy className="w-3 h-3" />
                    <span>Copy</span>
                  </>
                )}
              </button>
            )}
          </div>

          {/* 4. External Authority (MusicBrainz) */}
          <div className="flex items-center justify-between pt-1 border-t border-white/[0.04] text-[#8E8E93]">
            <span className="text-[11px]">External Authority</span>
            <a
              href={getMusicBrainzUrl()}
              target="_blank"
              rel="noopener noreferrer"
              className="text-[#D4AF37] hover:underline flex items-center gap-1 text-[11px] cursor-pointer transition-colors group"
              title={`Open MusicBrainz recording for "${track.title}"`}
            >
              <span>{(resolvedMbid || track.recordingId) ? 'MusicBrainz Record' : 'MusicBrainz Linked'}</span>
              <ExternalLink className="w-3 h-3 group-hover:translate-x-0.5 group-hover:-translate-y-0.5 transition-transform" />
            </a>
          </div>
        </div>
      </div>
    </div>
  )
}
