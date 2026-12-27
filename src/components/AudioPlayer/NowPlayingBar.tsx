import React, { useState, useEffect } from 'react'
import {
  Play,
  Pause,
  Square,
  SkipBack,
  SkipForward,
  Volume2,
  VolumeX,
  Repeat,
  Repeat1,
  Shuffle,
  Disc3,
  Speaker,
  Sparkles,
  Maximize2,
  ShieldCheck,
  Wifi,
  Smartphone,
  ChevronUp,
  Cpu,
  Layers,
  CheckCircle2,
  Lock,
  ListMusic,
  Zap,
  AlertTriangle,
  Server,
  Loader2,
} from 'lucide-react'
import { useAudioPlayer, useAudioProgress } from '../../context/AudioPlayerContext'
import { useOptionalEngineController } from '../../context/EngineControllerContext'
import { extractEngineArtworkReleaseId, useResolvedMediaUrl } from '../common/EngineArtworkImg'
import { resolveMediaUrl } from '../../services/tauriBridge'
import { resolveLoadingSubLabel } from '../../core/pendingPlayState'
import { useCorePlaybackClock } from '../../hooks/useCorePlaybackClock'
import { AudioDeviceSelectorModal } from './AudioDeviceSelectorModal'
import { graphEngine } from '../../core/graphEngine'
import { describeSignalPath, getEndpointDisplayName } from '../../core/endpointRouting'
import { CadenceLogo } from '../common/CadenceLogo'
import { UpnpPacerPill } from './UpnpPacerPill'

interface NowPlayingBarProps {
  onOpenSanctuary?: () => void
  onOpenRemoteModal?: () => void
  onOpenEngineSettings?: () => void
  topMode?: 'library' | 'curate' | 'maintain'
  isArtworkDockExpanded?: boolean
  onExpandArtworkDock?: () => void
}

const formatClockTime = (seconds: number) => {
  if (!seconds || isNaN(seconds) || seconds < 0) return '00:00'
  const mins = Math.floor(seconds / 60)
  const secs = Math.floor(seconds % 60)
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`
}

const NowPlayingScrubber: React.FC<{
  fallbackDuration: number
  hasTrack: boolean
  onSeek: (seconds: number) => void
}> = React.memo(({ fallbackDuration, hasTrack, onSeek }) => {
  const { currentTime, duration } = useAudioProgress()
  const effectiveDuration = duration > 0 ? duration : fallbackDuration
  const progressFraction =
    effectiveDuration > 0 ? Math.max(0, Math.min(1, currentTime / effectiveDuration)) : 0

  return (
    <div
      className={`absolute -top-[1.5px] left-4 right-4 h-[3px] hover:h-[5px] bg-white/[0.08] hover:bg-white/[0.18] rounded-full overflow-hidden cursor-pointer transition-[height,background-color] duration-150 group/scrub ${!hasTrack ? 'opacity-30 pointer-events-none' : ''
        }`}
      onClick={(e) => {
        if (!hasTrack) return
        const rect = e.currentTarget.getBoundingClientRect()
        const pct = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width))
        onSeek(pct * effectiveDuration)
      }}
      title={`Seek: ${formatClockTime(currentTime)} / ${effectiveDuration > 0 ? formatClockTime(effectiveDuration) : '00:00'}`}
    >
      <div
        className="w-full h-full origin-left bg-gradient-to-r from-[#D4AF37] via-[#F59E0B] to-[#10B981] transition-transform duration-150 ease-linear"
        style={{ transform: `scaleX(${progressFraction})` }}
      />
    </div>
  )
})

const NowPlayingElapsedTime: React.FC = React.memo(() => {
  const { currentTime } = useAudioProgress()
  return (
    <span className="text-[11px] font-mono tabular-nums text-[#8E8E93] w-10 text-right select-none">
      {formatClockTime(currentTime)}
    </span>
  )
})

const CoreScrubberBar: React.FC<{
  positionSeconds: number
  durationSeconds: number
  isPlaying: boolean
  isConnected: boolean
  hasTrack: boolean
  trackKey?: string | null
  onSeek: (seconds: number) => void
}> = React.memo(({ positionSeconds, durationSeconds, isPlaying, isConnected, hasTrack, trackKey, onSeek }) => {
  const displaySeconds = useCorePlaybackClock({
    corePositionSeconds: positionSeconds,
    isPlaying,
    isConnected,
    durationSeconds,
    trackKey,
  })
  const fraction =
    durationSeconds > 0 ? Math.max(0, Math.min(1, displaySeconds / durationSeconds)) : 0

  return (
    <div
      className={`absolute -top-[1.5px] left-4 right-4 h-[3px] hover:h-[5px] bg-white/[0.08] hover:bg-white/[0.18] rounded-full overflow-hidden cursor-pointer transition-[height,background-color] duration-150 ${!hasTrack ? 'opacity-30 pointer-events-none' : ''
        }`}
      onClick={(e) => {
        if (!hasTrack || durationSeconds <= 0) return
        const rect = e.currentTarget.getBoundingClientRect()
        const pct = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width))
        onSeek(pct * durationSeconds)
      }}
      title={`Seek: ${formatClockTime(displaySeconds)} / ${durationSeconds > 0 ? formatClockTime(durationSeconds) : '00:00'}`}
    >
      <div
        className="w-full h-full origin-left bg-gradient-to-r from-[#D4AF37] via-[#F59E0B] to-[#10B981] transition-transform duration-150 ease-linear"
        style={{ transform: `scaleX(${fraction})` }}
      />
    </div>
  )
})

const CoreElapsedTime: React.FC<{
  positionSeconds: number
  durationSeconds: number
  isPlaying: boolean
  isConnected: boolean
  trackKey?: string | null
}> = React.memo(({ positionSeconds, durationSeconds, isPlaying, isConnected, trackKey }) => {
  const displaySeconds = useCorePlaybackClock({
    corePositionSeconds: positionSeconds,
    isPlaying,
    isConnected,
    durationSeconds,
    trackKey,
  })
  return (
    <span className="text-[11px] font-mono tabular-nums text-[#8E8E93] w-10 text-right select-none">
      {formatClockTime(displaySeconds)}
    </span>
  )
})

const NowPlayingTotalTime: React.FC<{ fallbackDuration: number }> = React.memo(({ fallbackDuration }) => {
  const { duration } = useAudioProgress()
  const effectiveDuration = duration > 0 ? duration : fallbackDuration
  return (
    <span className="text-[11px] font-mono tabular-nums text-[#8E8E93] w-10 text-left select-none">
      {effectiveDuration > 0 ? formatClockTime(effectiveDuration) : '--:--'}
    </span>
  )
})

export const NowPlayingBar: React.FC<NowPlayingBarProps> = ({
  onOpenSanctuary,
  onOpenRemoteModal,
  onOpenEngineSettings,
  topMode,
  isArtworkDockExpanded = false,
  onExpandArtworkDock,
}) => {
  const {
    currentTrack,
    currentRelease,
    isPlaying,
    pendingPlay,
    isLoadingTrack,
    volume,
    isMuted,
    repeatMode,
    isShuffle,
    streamTelemetry,
    selectedEndpoint,
    activeBackendEndpoint,
    signalPathMode,
    endpointError,
    isPurityMode,
    isBitPerfect,
    outputSampleRate,
    deviceType,
    togglePurityMode,
    togglePlayPause,
    stop,
    nextTrack,
    prevTrack,
    seek,
    setVolume,
    toggleMute,
    toggleRepeat,
    toggleShuffle,
    upcomingTracks,
    rightSidebarTab,
    isRightSidebarOpen,
    toggleRightSidebar,
    isGapless,
    toggleGapless,
    settlingDelayMs,
    setSettlingDelay,
    nextTrackTransition,
  } = useAudioPlayer()

  const engine = useOptionalEngineController()
  const [isStopping, setIsStopping] = useState(false)
  const isCoreActive = Boolean(engine?.isCoreActive)
  const coreSnapshot = engine?.activeCoreSnapshot ?? null
  const coreCurrentEntry =
    isCoreActive && coreSnapshot?.queue.currentEntryId
      ? coreSnapshot.queue.entries.find((e) => e.entryId === coreSnapshot.queue.currentEntryId) ?? null
      : null
  const coreTrack =
    isCoreActive && coreCurrentEntry
      ? engine?.coreCatalogTracks.find((t) => t.id === coreCurrentEntry.trackId) ?? null
      : null

  const isLoading = isLoadingTrack || (isCoreActive && coreSnapshot?.playback.activity === 'loading')
  const showLoadingSpinner =
    Boolean(pendingPlay?.showSpinner) || (isCoreActive && coreSnapshot?.playback.activity === 'loading')
  const effectiveTrack = pendingPlay?.track ?? (isCoreActive ? coreTrack : currentTrack)
  const effectiveIsPlaying = isLoading
    ? false
    : isCoreActive
      ? coreSnapshot?.playback.activity === 'playing'
      : isPlaying
  const effectiveRepeat = isCoreActive ? coreSnapshot?.queue.repeat ?? 'off' : repeatMode
  const effectiveShuffle = isCoreActive ? coreSnapshot?.queue.shuffle ?? false : isShuffle
  const corePositionSeconds = isCoreActive ? coreSnapshot?.playback.positionSeconds ?? 0 : 0
  const engineLabel = isCoreActive ? engine?.state.view.session.active.label ?? 'Playback Engine' : 'Connect Engine'
  const engineConnected = isCoreActive ? Boolean(engine?.state.view.session.connected) : true
  const outputLabel = isCoreActive
    ? coreSnapshot?.output?.label || 'Core output'
    : getEndpointDisplayName(selectedEndpoint)

  const canStop =
    !isLoading &&
    (isCoreActive
      ? coreSnapshot?.playback.activity === 'playing' || coreSnapshot?.playback.activity === 'paused'
      : Boolean(currentTrack))

  const handleTogglePlayPause = () => {
    if (isLoading) return
    if (isCoreActive && engine) {
      void engine.coreTogglePlayPause()
      return
    }
    togglePlayPause()
  }

  const handleStop = async () => {
    if (isLoading || isStopping) return
    setIsStopping(true)
    try {
      if (isCoreActive && engine) {
        await engine.coreStop()
      } else {
        await stop()
      }
    } catch (err) {
      console.error('[NowPlayingBar] Stop failed:', err)
      const message =
        err instanceof Error && err.message
          ? err.message
          : 'Unable to stop playback on the engine.'
      if (typeof window !== 'undefined' && typeof CustomEvent !== 'undefined') {
        window.dispatchEvent(new CustomEvent('cadence:toast', { detail: message }))
      }
    } finally {
      setIsStopping(false)
    }
  }

  const handleNextTrack = () => {
    if (isCoreActive && engine) {
      void engine.coreNextTrack()
      return
    }
    nextTrack()
  }

  const handlePrevTrack = () => {
    if (isCoreActive && engine) {
      void engine.corePrevTrack()
      return
    }
    prevTrack()
  }

  const handleSeek = (seconds: number) => {
    if (isCoreActive && engine) {
      void engine.coreSeek(seconds)
      return
    }
    seek(seconds)
  }

  const handleToggleRepeat = () => {
    if (isCoreActive && engine) {
      const next = effectiveRepeat === 'off' ? 'all' : effectiveRepeat === 'all' ? 'one' : 'off'
      void engine.coreSetModes(next, effectiveShuffle)
      return
    }
    toggleRepeat()
  }

  const handleToggleShuffle = () => {
    if (isCoreActive && engine) {
      void engine.coreSetModes(effectiveRepeat, !effectiveShuffle)
      return
    }
    toggleShuffle()
  }

  const [isDeviceModalOpen, setIsDeviceModalOpen] = useState(false)
  const [isSignalPopoverOpen, setIsSignalPopoverOpen] = useState(false)

  const fallbackDuration = effectiveTrack?.durationSeconds || effectiveTrack?.duration || 0
  const resolvedRelease =
    pendingPlay?.release ??
    (isCoreActive
      ? (effectiveTrack?.releaseId
        ? engine?.coreCatalogReleases.find((r) => r.id === effectiveTrack.releaseId) ?? null
        : null)
      : (currentRelease || (currentTrack?.releaseId ? graphEngine.getReleaseById(currentTrack.releaseId) : null)))
  const rawCoverUrl = resolvedRelease?.coverArtUrl || resolvedRelease?.artwork?.frontCoverUrl
  const shouldBlockCoreArtFetch = isCoreActive && Boolean(pendingPlay)
  const resolvedMediaUrl = useResolvedMediaUrl(rawCoverUrl, !shouldBlockCoreArtFetch)
  const rawArtReleaseId = extractEngineArtworkReleaseId(rawCoverUrl)
  const coverUrl = shouldBlockCoreArtFetch
    ? rawArtReleaseId
      ? (engine?.getCachedCoreArtworkUrl(rawArtReleaseId) ?? '')
      : resolveMediaUrl(rawCoverUrl)
    : resolvedMediaUrl

  const [imgError, setImgError] = useState(false)

  useEffect(() => {
    setImgError(false)
  }, [coverUrl])

  const isDsd = (
    (isCoreActive ? effectiveTrack?.format : streamTelemetry?.format || effectiveTrack?.format) || ''
  )
    .toUpperCase()
    .includes('DSD')
  const isHiRes = isCoreActive
    ? Boolean(effectiveTrack?.isHighRes)
    : streamTelemetry?.isHighRes || currentTrack?.isHighRes

  const signalDesc = describeSignalPath({
    selectedEndpoint,
    activeBackendEndpoint,
    deviceType,
    signalPathMode,
    isPurityMode,
    isBitPerfect,
    volume,
    isMuted,
    outputSampleRate,
  })
  const isEndpointUnavailable = isCoreActive
    ? !engineConnected || !coreSnapshot?.output
    : activeBackendEndpoint === null || deviceType === 'unavailable'
  const ledColor = isEndpointUnavailable ? '#F43F5E' : isDsd ? '#818CF8' : isHiRes ? '#F59E0B' : '#10B981'
  const effectiveUpcomingCount = isCoreActive
    ? (engine?.coreUpcomingEntries.length ?? 0)
    : upcomingTracks.length

  if (!effectiveTrack && !isCoreActive && (topMode === 'curate' || topMode === 'maintain') && !isDeviceModalOpen && !isSignalPopoverOpen) {
    return null
  }

  return (
    <>
      {/* Floating Frosted Signal-Chain Transport Bar Dock */}
      <footer className="transport-bar-container fixed bottom-3 left-1/2 z-50 w-[calc(100%-1.5rem)] max-w-[2560px] -translate-x-1/2">
        <div className="glass-dropdown border border-white/[0.08] rounded-2xl h-[56px] px-4 grid grid-cols-[minmax(180px,0.85fr)_minmax(300px,auto)_minmax(0,1.4fr)] items-center gap-x-4 shadow-2xl relative select-none">
          {/* Subtle Top Specular Scrubber Highlight */}
          {isCoreActive ? (
            <CoreScrubberBar
              positionSeconds={corePositionSeconds}
              durationSeconds={fallbackDuration}
              isPlaying={effectiveIsPlaying}
              isConnected={engineConnected}
              hasTrack={Boolean(effectiveTrack)}
              trackKey={coreCurrentEntry?.entryId ?? effectiveTrack?.id ?? null}
              onSeek={handleSeek}
            />
          ) : (
            <NowPlayingScrubber
              fallbackDuration={fallbackDuration}
              hasTrack={Boolean(effectiveTrack)}
              onSeek={handleSeek}
            />
          )}

          {/* LEFT SECTION: TRACK CREDITS & NOW PLAYING TRIGGER */}
          <div className="transport-track flex items-center gap-2.5 min-w-0 max-w-[300px]">
            {/* Artwork Thumbnail (hidden when Left Rail artwork dock is expanded to avoid duplicate art) */}
            {(!isArtworkDockExpanded || !effectiveTrack) && (
              <div className="flex items-center gap-1 shrink-0">
                <div
                  onClick={onOpenSanctuary}
                  title="Open Now Playing (⌘L)"
                  className="relative w-9 h-9 rounded-md bg-[#131418] border border-white/[0.08] overflow-hidden shrink-0 flex items-center justify-center shadow-md cursor-pointer hover:border-white/30 transition-all group"
                >
                  {coverUrl && !imgError ? (
                    <img
                      src={coverUrl}
                      alt={effectiveTrack?.title || 'Album Art'}
                      onError={() => setImgError(true)}
                      className="w-full h-full object-cover group-hover:scale-105 transition-transform"
                    />
                  ) : (
                    <CadenceLogo variant="gold" className="w-5 h-5" />
                  )}
                  {effectiveIsPlaying && <div className="absolute inset-0 bg-white/[0.04] pointer-events-none" />}
                </div>
                {effectiveTrack && onExpandArtworkDock && (
                  <button
                    type="button"
                    onClick={onExpandArtworkDock}
                    aria-label="Show artwork preview in sidebar"
                    title="Show artwork preview"
                    className="p-1 rounded text-[#8E8E93] hover:text-white hover:bg-white/[0.08] transition-colors cursor-pointer"
                  >
                    <ChevronUp className="w-3.5 h-3.5" aria-hidden="true" />
                  </button>
                )}
              </div>
            )}

            {/* Track Info */}
            <div className="flex flex-col min-w-0 pr-1">
              <span
                onClick={onOpenSanctuary}
                className="text-xs font-semibold text-white truncate hover:underline cursor-pointer leading-tight"
                title={effectiveTrack?.title || 'No Track Selected'}
              >
                {effectiveTrack?.title || 'No Track Selected'}
              </span>
              <span
                className={`text-[11px] truncate leading-tight mt-0.5 ${showLoadingSpinner ? 'text-[#D4AF37] font-medium' : 'text-[#8E8E93]'}`}
                title={effectiveTrack?.artistCredit || 'Select a track to play'}
              >
                {showLoadingSpinner
                  ? resolveLoadingSubLabel(pendingPlay)
                  : effectiveTrack?.artistCredit || 'Cadence Audiophile Player'}
              </span>
            </div>
          </div>

          {/* CENTER SECTION: TACTILE TRANSPORT CONTROLS (SINGLE-AXIS 56PX) */}
          <div className={`transport-controls flex items-center justify-center gap-2 sm:gap-3 min-w-0 transition-opacity ${!effectiveTrack ? 'opacity-40 pointer-events-none' : ''}`}>
            {/* Elapsed Time */}
            {isCoreActive ? (
              <CoreElapsedTime
                positionSeconds={corePositionSeconds}
                durationSeconds={fallbackDuration}
                isPlaying={effectiveIsPlaying}
                isConnected={engineConnected}
                trackKey={coreCurrentEntry?.entryId ?? effectiveTrack?.id ?? null}
              />
            ) : (
              <NowPlayingElapsedTime />
            )}

            {/* Shuffle Button */}
            <button
              onClick={handleToggleShuffle}
              title={effectiveShuffle ? 'Shuffle On' : 'Shuffle Off'}
              className={`p-1.5 rounded-md transition-colors cursor-pointer ${effectiveShuffle ? 'text-[#D4AF37]' : 'text-[#636366] hover:text-[#8E8E93]'
                }`}
            >
              <Shuffle className="w-3.5 h-3.5" />
            </button>

            {/* Prev Track */}
            <button
              onClick={handlePrevTrack}
              title="Previous Track (⌘Left)"
              className="p-1.5 rounded-md text-[#E5E5EA] hover:text-white transition-colors cursor-pointer"
            >
              <SkipBack className="w-4 h-4 fill-current" />
            </button>

            {/* Play / Pause Tactile Button */}
            <button
              onClick={handleTogglePlayPause}
              aria-busy={showLoadingSpinner || undefined}
              title={
                showLoadingSpinner
                  ? resolveLoadingSubLabel(pendingPlay)
                  : effectiveIsPlaying
                    ? 'Pause (Space)'
                    : 'Play (Space)'
              }
              className="w-8 h-8 rounded-full bg-white hover:bg-white/95 active:scale-95 text-black font-bold flex items-center justify-center shadow-lg transition-transform cursor-pointer shrink-0"
            >
              {showLoadingSpinner ? (
                <Loader2 className="w-4 h-4 animate-spin text-black" />
              ) : effectiveIsPlaying ? (
                <Pause className="w-3.5 h-3.5 fill-black stroke-black" />
              ) : (
                <Play className="w-3.5 h-3.5 fill-black stroke-black ml-0.5" />
              )}
            </button>

            {/* Stop Button */}
            {canStop && (
              <button
                type="button"
                onClick={() => void handleStop()}
                disabled={isStopping}
                aria-busy={isStopping || undefined}
                aria-label="Stop playback"
                title={isStopping ? 'Stopping playback…' : 'Stop playback'}
                className="p-1.5 rounded-md text-[#E5E5EA] hover:text-white hover:bg-white/10 active:bg-white/20 transition-colors cursor-pointer disabled:opacity-60 disabled:cursor-wait"
              >
                {isStopping ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Square className="w-3 h-3 fill-current" />
                )}
              </button>
            )}

            {/* Next Track */}
            <button
              onClick={handleNextTrack}
              title="Next Track (⌘Right)"
              className="p-1.5 rounded-md text-[#E5E5EA] hover:text-white transition-colors cursor-pointer"
            >
              <SkipForward className="w-4 h-4 fill-current" />
            </button>

            {/* Repeat Mode Button */}
            <button
              onClick={handleToggleRepeat}
              title={`Repeat: ${effectiveRepeat.toUpperCase()}`}
              className={`p-1.5 rounded-md transition-colors cursor-pointer ${effectiveRepeat !== 'off' ? 'text-[#D4AF37]' : 'text-[#636366] hover:text-[#8E8E93]'
                }`}
            >
              {effectiveRepeat === 'one' ? (
                <Repeat1 className="w-3.5 h-3.5" />
              ) : (
                <Repeat className="w-3.5 h-3.5" />
              )}
            </button>

            {/* Remaining / Total Time */}
            {isCoreActive ? (
              <span className="text-[11px] font-mono tabular-nums text-[#8E8E93] w-10 text-left select-none">
                {fallbackDuration > 0 ? formatClockTime(fallbackDuration) : '--:--'}
              </span>
            ) : (
              <NowPlayingTotalTime fallbackDuration={fallbackDuration} />
            )}
          </div>

          {/* RIGHT SECTION: SEPARATE ENGINE & AUDIO OUTPUT CONTROLS, SIGNAL PATH, QUEUE & PLAYLISTS */}
          <div className="transport-actions flex items-center justify-end gap-2 min-w-0 relative">
            {/* Separate Playback Engine Selector */}
            <button
              type="button"
              onClick={() => onOpenEngineSettings?.()}
              aria-label={`Playback engine: ${engineLabel}${!engineConnected ? ' (Disconnected)' : ''}`}
              title={`Playback engine: ${engineLabel}${!engineConnected ? ' — Disconnected' : ''}`}
              className={`flex items-center gap-1.5 px-2 py-1 rounded-lg border text-[11px] font-medium transition-all cursor-pointer shrink-0 ${isCoreActive
                ? engineConnected
                  ? 'bg-[#D4AF37]/12 border-[#D4AF37]/35 text-[#F5F5F7]'
                  : 'bg-rose-500/12 border-rose-500/35 text-rose-200'
                : 'bg-white/[0.04] hover:bg-white/[0.08] border-white/[0.06] text-[#8E8E93] hover:text-white'
                }`}
            >
              <Server className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
              <span className="hidden xl:inline max-w-[90px] truncate">{engineLabel}</span>
            </button>

            {/* Separate Audio Output Device Modal Trigger */}
            <button
              type="button"
              onClick={() => setIsDeviceModalOpen(true)}
              aria-label={`Audio output: ${outputLabel}${isEndpointUnavailable ? ' (Unavailable)' : ''}`}
              title={`Audio output: ${outputLabel}${isEndpointUnavailable ? ' (Unavailable)' : ''}`}
              className="flex items-center gap-1.5 px-2 py-1 rounded-lg bg-white/[0.04] hover:bg-white/[0.08] border border-white/[0.06] text-[#8E8E93] hover:text-white transition-all cursor-pointer shrink-0 text-[11px]"
            >
              <Speaker className={`w-3.5 h-3.5 shrink-0 ${isEndpointUnavailable ? 'text-rose-400' : 'text-[#D4AF37]'}`} aria-hidden="true" />
              <span className="hidden 2xl:inline max-w-[96px] truncate text-[#D1D1D6]">{outputLabel}</span>
            </button>

            {isCoreActive && coreSnapshot?.output?.transport === 'upnp' && engine?.engineClient && (
              <UpnpPacerPill
                key={`${engine.engineClient.profile.engineId}:${engine.engineClient.profile.libraryId}:${coreSnapshot.output.id}:${coreSnapshot.queue.currentEntryId}`}
                client={engine.engineClient}
                subscribe={engine.subscribeEngineEvents}
                connected={engineConnected}
                playing={effectiveIsPlaying}
              />
            )}

            {/* Volume Control */}
            <div className="transport-volume flex items-center gap-1 shrink-0">
              <button
                onClick={toggleMute}
                disabled={isPurityMode}
                title={
                  isPurityMode
                    ? 'Volume locked in Bit-Perfect Purity Mode (Unity Gain)'
                    : isMuted
                      ? 'Unmute'
                      : 'Mute'
                }
                className={`p-1 rounded transition-colors ${isPurityMode
                  ? 'text-amber-400 opacity-80 cursor-not-allowed'
                  : 'text-[#8E8E93] hover:text-white cursor-pointer'
                  }`}
              >
                {isPurityMode ? (
                  <ShieldCheck className="w-3.5 h-3.5 text-amber-400" />
                ) : isMuted || volume === 0 ? (
                  <VolumeX className="w-3.5 h-3.5 text-rose-400" />
                ) : (
                  <Volume2 className="w-3.5 h-3.5 text-[#E5E5EA]" />
                )}
              </button>
              <input
                type="range"
                min={0}
                max={1}
                step={0.01}
                value={isPurityMode ? 1 : isMuted ? 0 : volume}
                disabled={isPurityMode}
                onChange={(e) => setVolume(Number(e.target.value))}
                className={`transport-volume-slider w-14 h-1 rounded-lg appearance-none transition-all ${isPurityMode
                  ? 'bg-amber-400/40 accent-amber-400 cursor-not-allowed'
                  : 'bg-white/[0.15] accent-white cursor-pointer'
                  }`}
                title={
                  isPurityMode
                    ? 'Bit-Perfect Unity Gain (0 dB Lock): Adjust volume on analog preamplifier/DAC.'
                    : `Volume: ${Math.round((isMuted ? 0 : volume) * 100)}%`
                }
              />
            </div>

            {/* The Clickable Audiophile Signal Path Pill */}
            {effectiveTrack && (
              <button
                onClick={() => setIsSignalPopoverOpen((prev) => !prev)}
                title="Inspect Deterministic Bit-Perfect Signal Path & DAC Clock"
                className="transport-signal-button flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-white/[0.04] hover:bg-white/[0.08] border border-white/[0.08] text-[11px] font-mono transition-all cursor-pointer shadow-sm group shrink-0"
              >
                <span
                  className="w-2 h-2 rounded-full shadow-sm"
                  style={{ backgroundColor: ledColor }}
                />
                <span className="transport-signal-label text-[#F5F5F7] font-semibold">
                  {(isCoreActive ? effectiveTrack?.format : streamTelemetry?.format || effectiveTrack?.format) || 'PCM'}
                </span>
                <span className="transport-signal-label text-[#8E8E93]">→</span>
                <span className="transport-signal-label text-[#8E8E93] truncate max-w-[110px]">
                  {isCoreActive ? outputLabel : signalDesc.pillLabel}
                </span>
              </button>
            )}

            {/* Anchored Gapless Playback Toggle */}
            <button
              onClick={() => toggleGapless()}
              title={`Gapless Playback: ${isGapless ? 'Enabled' : 'Disabled'} • Click to toggle`}
              className="transport-toggle-button flex items-center gap-1.5 px-2 py-1 rounded-full bg-white/[0.04] hover:bg-white/[0.08] border border-white/[0.08] text-[10px] font-mono transition-all cursor-pointer shadow-sm select-none shrink-0"
            >
              <Sparkles className={`w-3 h-3 ${isGapless ? 'text-emerald-400' : 'text-neutral-500'}`} />
              <span className={`transport-secondary-label ${isGapless ? 'text-emerald-300' : 'text-neutral-400'}`}>Gapless</span>
            </button>

            {/* Dedicated Now Playing Queue Toggle (Matching Mockup) */}
            <button
              onClick={() => toggleRightSidebar('queue')}
              title={`Now Playing Queue (⌘U / Q) • ${effectiveUpcomingCount} upcoming`}
              className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl border text-xs font-medium transition-all cursor-pointer select-none ${isRightSidebarOpen && rightSidebarTab === 'queue'
                ? 'bg-emerald-500/20 border-emerald-500/40 text-emerald-300 font-semibold shadow-sm shadow-emerald-500/20'
                : 'bg-white/[0.04] hover:bg-white/[0.08] border-white/[0.06] text-[#8E8E93] hover:text-white'
                }`}
            >
              <ListMusic className="w-3.5 h-3.5 text-emerald-400" />
              <span className="transport-secondary-label">Queue</span>
              {effectiveUpcomingCount > 0 && (
                <span className="flex h-3.5 min-w-[14px] items-center justify-center rounded-full bg-emerald-500 px-1 text-[9px] font-mono font-bold text-black shadow-sm">
                  {effectiveUpcomingCount}
                </span>
              )}
            </button>

            {/* Dedicated Playlists Toggle (Matching Mockup) */}
            <button
              onClick={() => toggleRightSidebar('playlists')}
              title="Curated Audiophile Playlists"
              className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl border text-xs font-medium transition-all cursor-pointer select-none ${isRightSidebarOpen && rightSidebarTab === 'playlists'
                ? 'bg-emerald-500/20 border-emerald-500/40 text-emerald-300 font-semibold shadow-sm shadow-emerald-500/20'
                : 'bg-white/[0.04] hover:bg-white/[0.08] border-white/[0.06] text-[#8E8E93] hover:text-white'
                }`}
            >
              <Disc3 className="w-3.5 h-3.5 text-emerald-400" />
              <span className="transport-secondary-label">Playlists</span>
            </button>

            {/* Mobile Remote Pairing */}
            <button
              onClick={() => onOpenRemoteModal?.()}
              title="Mobile Remote: Scan QR to control Cadence from iPhone / iPad"
              className="p-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.08] text-[#8E8E93] hover:text-white transition-all cursor-pointer"
            >
              <Smartphone className="w-3.5 h-3.5" />
            </button>

            {/* Now Playing Trigger (Secondary Fallback) */}
            {onOpenSanctuary && (
              <button
                type="button"
                onClick={onOpenSanctuary}
                aria-label="Open Now Playing"
                title="Open Now Playing (⌘L)"
                className="p-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.08] text-[#8E8E93] hover:text-white transition-all cursor-pointer"
              >
                <Maximize2 className="w-3.5 h-3.5" aria-hidden="true" />
              </button>
            )}
          </div>
        </div>

        {/* Apple-Style Translucent Popover: The Deterministic Signal Path & Audiophile DAC Controls */}
        {isSignalPopoverOpen && (
          <div
            onClick={(e) => e.stopPropagation()}
            className="absolute bottom-16 right-4 w-88 glass-dropdown rounded-2xl p-4 border border-white/[0.1] shadow-2xl animate-in zoom-in-95 duration-150 z-50 text-xs font-mono"
          >
            <div className="flex items-center justify-between pb-2 border-b border-white/[0.08] mb-3">
              <span className="font-bold text-white text-xs flex items-center gap-1.5">
                {isEndpointUnavailable ? (
                  <AlertTriangle className="w-3.5 h-3.5 text-rose-400" />
                ) : (
                  <CheckCircle2 className="w-3.5 h-3.5 text-[#10B981]" />
                )}
                <span>
                  {isEndpointUnavailable
                    ? 'Audio Signal Path · Unavailable'
                    : signalDesc.isProvenBitPerfect
                      ? 'UPnP Raw Signal Path'
                      : 'Audio Signal Path Telemetry'}
                </span>
              </span>
              <button
                onClick={() => setIsSignalPopoverOpen(false)}
                className="text-[#8E8E93] hover:text-white p-0.5 cursor-pointer"
              >
                ✕
              </button>
            </div>

            <div className="space-y-3">
              {/* Step 1: Source */}
              <div className="flex items-start gap-2.5">
                <div className="w-5 h-5 rounded-full bg-white/[0.06] flex items-center justify-center text-[10px] text-[#D4AF37] shrink-0 mt-0.5">
                  1
                </div>
                <div>
                  <div className="text-[#8E8E93] text-[10px]">Source Ground Truth</div>
                  <div className="text-white font-semibold">
                    {streamTelemetry?.format || currentTrack?.format || 'PCM'}
                    {streamTelemetry?.sampleRate ? ` · ${streamTelemetry.sampleRate / 1000}kHz` : ''}
                    {streamTelemetry?.bitDepth ? `/${streamTelemetry.bitDepth}b` : ''}
                  </div>
                </div>
              </div>

              {/* Step 2: Buffer / Path */}
              <div className="flex items-start gap-2.5">
                <div className="w-5 h-5 rounded-full bg-white/[0.06] flex items-center justify-center text-[10px] text-[#10B981] shrink-0 mt-0.5">
                  2
                </div>
                <div>
                  <div className="text-[#8E8E93] text-[10px]">{signalDesc.clockStepTitle}</div>
                  <div className="text-white font-semibold flex items-center gap-1.5 flex-wrap">
                    <span>{signalDesc.transportLabel}</span>
                    {signalDesc.isProvenBitPerfect && (
                      <span className="text-[9px] px-1.5 py-0.2 rounded bg-emerald-500/20 text-emerald-300">
                        Raw Untouched File
                      </span>
                    )}
                  </div>
                </div>
              </div>

              {/* Step 3: Processing / Engine */}
              <div className="flex items-start gap-2.5">
                <div className="w-5 h-5 rounded-full bg-white/[0.06] flex items-center justify-center text-[10px] text-[#818CF8] shrink-0 mt-0.5">
                  3
                </div>
                <div>
                  <div className="text-[#8E8E93] text-[10px]">Transport & Mixing Stage</div>
                  <div className="text-white font-semibold">
                    {signalDesc.clockStepDetail}
                  </div>
                </div>
              </div>

              {/* Step 4: Active Backend Endpoint */}
              <div className="flex items-start gap-2.5">
                <div className="w-5 h-5 rounded-full bg-white/[0.06] flex items-center justify-center text-[10px] text-[#F59E0B] shrink-0 mt-0.5">
                  4
                </div>
                <div className="min-w-0">
                  <div className="text-[#8E8E93] text-[10px]">Active Backend Output</div>
                  <div className="text-white font-semibold truncate max-w-[220px]">
                    {signalDesc.transportDetail}
                  </div>
                  {endpointError && (
                    <div className="text-[10px] text-rose-300 mt-0.5 break-words">
                      {endpointError}
                    </div>
                  )}
                </div>
              </div>

              {/* Step 5: Gain Integrity */}
              <div className="pt-2 border-t border-white/[0.06] flex items-center justify-between text-[10px]">
                <span className="text-[#8E8E93]">Gain Stage:</span>
                <span className={`${signalDesc.gainIsLocked ? 'text-amber-400' : 'text-[#E5E5EA]'} font-semibold flex items-center gap-1`}>
                  {signalDesc.gainIsLocked && <Lock className="w-2.5 h-2.5" />}
                  <span>{signalDesc.gainLabel}</span>
                </span>
              </div>

              {/* Step 6: Hardware Clock Resync Transition Warning */}
              {nextTrackTransition && (
                <div className="p-2.5 rounded-xl border border-amber-500/20 bg-amber-500/[0.06] flex items-start gap-2 text-amber-300">
                  <Zap className="w-3.5 h-3.5 shrink-0 text-amber-400 mt-0.5" />
                  <div className="flex-1 min-w-0 text-[10px]">
                    <div className="font-semibold text-amber-200">Hardware Clock Resync</div>
                    <div className="text-amber-300/80 mt-0.5">{nextTrackTransition.warningLabel}</div>
                  </div>
                  <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[9px] font-mono text-amber-400 border border-amber-500/20 shrink-0">
                    {nextTrackTransition.settlingDelayMs}ms
                  </span>
                </div>
              )}

              {/* Step 7: DAC Settling Delay Selector */}
              <div className="pt-2 border-t border-white/[0.06] flex items-center justify-between text-[11px]">
                <span className="text-[#8E8E93]">DAC Settling Delay:</span>
                <select
                  value={settlingDelayMs}
                  onChange={(e) => setSettlingDelay(parseInt(e.target.value, 10))}
                  className="rounded-lg border border-white/10 bg-white/5 px-2 py-1 text-[11px] text-white focus:outline-none focus:border-emerald-500/50 cursor-pointer"
                >
                  <option value="0" className="bg-neutral-900">0ms (Instant)</option>
                  <option value="150" className="bg-neutral-900">150ms (Same-Clock)</option>
                  <option value="350" className="bg-neutral-900">350ms (Default)</option>
                  <option value="500" className="bg-neutral-900">500ms (R2R / FPGA)</option>
                  <option value="1000" className="bg-neutral-900">1000ms (Master Clock)</option>
                  <option value="1500" className="bg-neutral-900">1500ms (Relay Lock)</option>
                </select>
              </div>

              {/* Step 8: Gapless Buffer Pre-Roll Toggle */}
              <div className="flex items-center justify-between text-[11px] pt-1">
                <span className="text-[#8E8E93]">Gapless Playback:</span>
                <button
                  type="button"
                  onClick={() => toggleGapless()}
                  className={`px-2.5 py-1 rounded-lg text-[10px] font-mono font-semibold transition-all cursor-pointer ${isGapless
                    ? 'bg-emerald-500/20 text-emerald-400 border border-emerald-500/30'
                    : 'bg-white/5 text-neutral-400 border border-white/10'
                    }`}
                >
                  {isGapless ? 'ENABLED' : 'DISABLED'}
                </button>
              </div>
            </div>
          </div>
        )}
      </footer>

      {/* Audio Hardware DAC & Output Device Modal */}
      <AudioDeviceSelectorModal
        isOpen={isDeviceModalOpen}
        onClose={() => setIsDeviceModalOpen(false)}
      />
    </>
  )
}
