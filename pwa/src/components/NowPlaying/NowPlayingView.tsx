import React, { useState, useEffect, useRef } from 'react';
import { Play, Pause, SkipBack, SkipForward, Disc3, Shield, ShieldAlert, RefreshCw, Speaker, ChevronDown, Sparkles, ListMusic } from 'lucide-react';
import type { PlaybackStatus, AudioStreamInfo, EngineKind } from '../../types/remote';
import { getArtworkUrl } from '../../services/api';
import { VolumeGuard } from './VolumeGuard';

interface NowPlayingViewProps {
  status: PlaybackStatus;
  token: string;
  baseUrl?: string;
  engineKind?: EngineKind;
  getArtworkVersion?: (releaseId: string) => number | undefined;
  onClose?: () => void;
  onOpenQueue?: () => void;
  onOpenMoreLikeThis?: () => void;
  onPlayPause: () => void;
  onNextTrack: () => void;
  onPrevTrack: () => void;
  onSeek: (posSecs: number) => void;
  onVolumeChange: (vol: number) => void;
  onTogglePurity: (enabled: boolean) => void;
  outputDevices: string[];
  isLoadingDevices: boolean;
  isChangingDevice: boolean;
  deviceError: string | null;
  canRefreshOutputs?: boolean;
  onChangeOutputDevice: (deviceName: string) => void;
  onRefreshOutputDevices: () => void;
}

function formatTime(seconds: number): string {
  if (isNaN(seconds) || seconds < 0) return '0:00';
  const mins = Math.floor(seconds / 60);
  const secs = Math.floor(seconds % 60);
  return `${mins}:${secs < 10 ? '0' : ''}${secs}`;
}

function formatSignalSource(stream?: AudioStreamInfo | null): string {
  if (!stream) return 'PCM';
  const fmt = (stream.format || 'PCM').toUpperCase();
  if (fmt.includes('DSD') || fmt.includes('DSF') || fmt.includes('DFF')) {
    let rateStr = '';
    if (stream.sampleRate) {
      const mhz = (stream.sampleRate / 1000000).toFixed(1);
      rateStr = ` ${mhz}MHz`;
    }
    return `${fmt}${rateStr}`;
  }
  const sr = stream.sampleRate ? ` ${(stream.sampleRate / 1000).toFixed(1).replace('.0', '')}kHz` : '';
  const bd = stream.bitDepth ? `/${stream.bitDepth}bit` : '';
  return `${fmt}${sr}${bd}`;
}

export const NowPlayingView: React.FC<NowPlayingViewProps> = ({
  status,
  token,
  baseUrl,
  engineKind,
  getArtworkVersion,
  onClose,
  onOpenQueue,
  onOpenMoreLikeThis,
  onPlayPause,
  onNextTrack,
  onPrevTrack,
  onSeek,
  onVolumeChange,
  onTogglePurity,
  outputDevices,
  isLoadingDevices,
  isChangingDevice,
  deviceError,
  canRefreshOutputs = true,
  onChangeOutputDevice,
  onRefreshOutputDevices,
}) => {
  const [sliderPos, setSliderPos] = useState<number>(status.positionSecs);
  const [displayPosition, setDisplayPosition] = useState<number>(status.positionSecs);
  const [isScrubbing, setIsScrubbing] = useState<boolean>(false);
  const [artworkLoaded, setArtworkLoaded] = useState<boolean>(false);
  const positionAnchor = useRef({ position: status.positionSecs, at: performance.now() });

  // Android hardware back button & iOS edge swipe integration
  useEffect(() => {
    if (!onClose) return;
    window.history.pushState({ modal: 'now-playing' }, '');
    const handlePopState = () => {
      onClose();
    };
    window.addEventListener('popstate', handlePopState);
    return () => {
      window.removeEventListener('popstate', handlePopState);
    };
  }, [onClose]);

  const handleDismiss = () => {
    if (window.history.state?.modal === 'now-playing') {
      window.history.back();
    } else if (onClose) {
      onClose();
    }
  };

  useEffect(() => {
    if (!onClose) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        if (window.history.state?.modal === 'now-playing') {
          window.history.back();
        } else {
          onClose();
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onClose]);

  // Sync slider position with server updates when not scrubbing
  useEffect(() => {
    if (!isScrubbing) {
      setSliderPos(status.positionSecs);
    }
    positionAnchor.current = { position: status.positionSecs, at: performance.now() };
    setDisplayPosition(status.positionSecs);
  }, [status.positionSecs, status.isPlaying, status.isPaused, status.currentFile, isScrubbing]);

  // 1 Hz monotonic playback timer anchored on last authoritative server position
  useEffect(() => {
    if (!status.isPlaying || status.isPaused || isScrubbing) return;
    positionAnchor.current = { position: status.positionSecs, at: performance.now() };
    const tick = () => {
      const elapsed = Math.max(0, (performance.now() - positionAnchor.current.at) / 1000);
      const next = Math.min(
        status.durationSecs || Number.POSITIVE_INFINITY,
        positionAnchor.current.position + elapsed
      );
      setDisplayPosition(next);
    };
    let interval: number | undefined;
    const onVisibilityChange = () => {
      if (document.visibilityState === 'visible') {
        tick();
        if (interval === undefined) interval = window.setInterval(tick, 1000);
      } else if (interval !== undefined) {
        window.clearInterval(interval);
        interval = undefined;
      }
    };
    onVisibilityChange();
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      if (interval !== undefined) window.clearInterval(interval);
      document.removeEventListener('visibilitychange', onVisibilityChange);
    };
  }, [status.isPlaying, status.isPaused, status.durationSecs, status.currentFile, isScrubbing]);

  const stream = status.streamInfo;
  const trackTitle = stream?.title || (status.currentFile ? status.currentFile.split(/[/\\]/).pop() : 'No Track Loaded');
  const artistName = stream?.artist || 'Cadence Transport Engine';
  const albumName = stream?.album || 'Ready for Playback';

  const artworkId = stream?.releaseId || status.currentFile || '';
  const artworkUrl = artworkId
    ? getArtworkUrl(artworkId, token, baseUrl, engineKind, getArtworkVersion?.(artworkId))
    : '';
  const upnpRouteLocked = Boolean(status.isPlaying && status.activeDevice?.startsWith('[UPnP]'));
  const hideOutputSelector = upnpRouteLocked || Boolean(engineKind === 'core' && (status.isPlaying || status.isPaused));

  const handleSliderChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    setSliderPos(parseFloat(e.target.value));
  };

  const handleSliderCommit = () => {
    setIsScrubbing(false);
    onSeek(sliderPos);
  };

  const dspModeNode = status.purityMode
    ? 'PURITY (0dB)'
    : status.isBitPerfect
    ? 'RAW STREAM'
    : 'OS MIXER';
  const outputNode = status.activeDevice ? status.activeDevice.replace(/^\[.*?\]\s*/, '') : 'WASAPI Shared';

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Now Playing"
      className="flex-1 flex flex-col justify-between items-center px-4 sm:px-6 py-3 overflow-y-auto no-scrollbar max-w-md [@media(max-height:540px)_and_(orientation:landscape)]:max-w-4xl mx-auto w-full select-none"
    >
      {/* Modal Dismiss Affordance (Apple HIG) */}
      {onClose && (
        <div className="w-full flex items-center justify-between pb-1 shrink-0">
          <button
            type="button"
            onClick={handleDismiss}
            className="min-w-[44px] min-h-[44px] rounded-full flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800/60 active:scale-95 transition-all"
            aria-label="Dismiss Now Playing"
          >
            <ChevronDown className="w-6 h-6" />
          </button>
          <span className="text-sm font-semibold tracking-tight text-zinc-100">Now Playing</span>
          {onOpenQueue ? (
            <button
              type="button"
              onClick={onOpenQueue}
              className="min-w-[44px] min-h-[44px] rounded-full flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800/60 active:scale-95 transition-all"
              aria-label="Open Queue"
            >
              <ListMusic className="w-5 h-5" />
            </button>
          ) : (
            <div className="w-11" />
          )}
        </div>
      )}

      {/* Main Content: stacked portrait, side-by-side in short landscape */}
      <div className="w-full flex-1 flex flex-col items-center justify-between [@media(max-height:540px)_and_(orientation:landscape)]:grid [@media(max-height:540px)_and_(orientation:landscape)]:grid-cols-[auto_1fr] [@media(max-height:540px)_and_(orientation:landscape)]:gap-6 [@media(max-height:540px)_and_(orientation:landscape)]:items-center">
      {/* TIER 3: Artwork Section */}
      <div className="relative my-auto flex flex-col items-center">
        <div
          className={`relative w-60 h-60 sm:w-68 sm:h-68 [@media(max-height:540px)_and_(orientation:landscape)]:w-40 [@media(max-height:540px)_and_(orientation:landscape)]:h-40 rounded-3xl overflow-hidden bg-zinc-900 border border-zinc-800 shadow-2xl transition-all duration-700 ${
            status.isPlaying ? 'shadow-[0_0_35px_rgba(212,175,55,0.18)]' : ''
          }`}
        >
          {artworkUrl ? (
            <img
              src={artworkUrl}
              alt={trackTitle || 'Album Art'}
              onLoad={() => setArtworkLoaded(true)}
              onError={() => setArtworkLoaded(false)}
              className={`w-full h-full object-cover transition-opacity duration-300 ${
                artworkLoaded ? 'opacity-100' : 'opacity-0'
              }`}
            />
          ) : null}

          {/* Fallback vinyl graphic */}
          {(!artworkUrl || !artworkLoaded) && (
            <div className="absolute inset-0 flex flex-col items-center justify-center bg-gradient-to-br from-zinc-900 via-zinc-950 to-black text-zinc-600">
              <Disc3 className="w-20 h-20 stroke-[1.2]" />
              <span className="text-[10px] font-mono tracking-widest text-zinc-500 mt-2">CADENCE ENGINE</span>
            </div>
          )}
        </div>
      </div>

      <div className="w-full flex flex-col items-center min-w-0">
      {/* Track Metadata & Dynamic Range */}
      <div className="w-full text-center mt-3 mb-2">
        <h2 className="text-xl sm:text-2xl font-bold tracking-tight text-zinc-100 truncate">
          {trackTitle}
        </h2>
        <p className="text-sm font-medium text-zinc-400 truncate mt-1">
          {artistName}
        </p>
        <p className="text-xs text-zinc-600 truncate mt-0.5">
          {albumName}
        </p>

        {/* Dynamic Range Badge & Container Spec */}
        <div className="inline-flex items-center space-x-2 mt-2">
          {typeof stream?.drScore === 'number' && stream.drScore > 0 && (
            <span className="px-2 py-0.5 rounded-full bg-amber-500/15 border border-amber-500/30 text-[10px] font-mono font-bold text-amber-400">
              DR {stream.drScore}
            </span>
          )}
          {stream && (
            <div className="inline-flex items-center space-x-1.5 px-3 py-0.5 rounded-full bg-zinc-900/90 border border-zinc-800 text-[11px] font-mono text-[#D4AF37]">
              <span className="w-1.5 h-1.5 rounded-full bg-[#D4AF37]" />
              <span>{formatSignalSource(stream)}</span>
            </div>
          )}
        </div>
      </div>

      {/* Scrubber Progress Bar */}
      <div className="w-full max-w-sm flex flex-col space-y-1 mb-2">
        <div className="relative flex items-center">
          <input
            type="range"
            aria-label="Playback position"
            aria-valuetext={`${formatTime(isScrubbing ? sliderPos : displayPosition)} of ${formatTime(status.durationSecs)}`}
            min="0"
            max={status.durationSecs > 0 ? status.durationSecs : 100}
            step="0.5"
            value={isScrubbing ? sliderPos : displayPosition}
            onMouseDown={() => setIsScrubbing(true)}
            onTouchStart={() => setIsScrubbing(true)}
            onChange={handleSliderChange}
            onMouseUp={handleSliderCommit}
            onTouchEnd={handleSliderCommit}
            className="w-full h-1.5 bg-zinc-800 rounded-lg appearance-none cursor-pointer accent-[#D4AF37]"
          />
        </div>
        <div className="flex justify-between text-[11px] font-mono text-zinc-500 px-0.5">
          <span>{formatTime(isScrubbing ? sliderPos : displayPosition)}</span>
          <span>-{formatTime(Math.max(0, status.durationSecs - (isScrubbing ? sliderPos : displayPosition)))}</span>
        </div>
      </div>

      {/* Transport Controls (Apple HIG 48px+ Touch Targets) */}
      <div className="flex items-center justify-center space-x-6 mb-4">
        <button
          onClick={onPrevTrack}
          aria-label="Previous Track"
          className="w-12 h-12 rounded-full flex items-center justify-center text-zinc-300 hover:text-white hover:bg-zinc-800/60 active:scale-95 transition-all"
        >
          <SkipBack className="w-6 h-6 fill-current" />
        </button>

        <button
          onClick={onPlayPause}
          aria-label={status.isPlaying ? 'Pause' : 'Play'}
          className="w-16 h-16 rounded-full bg-[#D4AF37] text-zinc-950 flex items-center justify-center shadow-[0_0_25px_rgba(212,175,55,0.35)] hover:brightness-110 active:scale-95 transition-all"
        >
          {status.isPlaying ? (
            <Pause className="w-7 h-7 fill-current" />
          ) : (
            <Play className="w-7 h-7 fill-current translate-x-0.5" />
          )}
        </button>

        <button
          onClick={onNextTrack}
          aria-label="Next Track"
          className="w-12 h-12 rounded-full flex items-center justify-center text-zinc-300 hover:text-white hover:bg-zinc-800/60 active:scale-95 transition-all"
        >
          <SkipForward className="w-6 h-6 fill-current" />
        </button>
      </div>

      {/* More Like This Discovery Action */}
      {onOpenMoreLikeThis && Boolean(status.currentFile) && (
        <button
          type="button"
          onClick={onOpenMoreLikeThis}
          className="w-full max-w-sm min-h-[48px] mb-3 rounded-2xl bg-[#171920] hover:bg-[#1F222B] border border-zinc-800/90 px-4 py-3 flex items-center justify-center gap-2.5 text-sm font-semibold text-zinc-100 active:scale-[0.98] transition-all"
        >
          <Sparkles className="w-4 h-4 text-[#D4AF37]" aria-hidden="true" />
          <span>More Like This</span>
        </button>
      )}

      <details className="group w-full max-w-sm mb-4 border-t border-zinc-800">
        <summary className="min-h-14 flex cursor-pointer list-none items-center justify-between gap-3 py-3 text-left focus-visible:outline-2 focus-visible:outline-[#D4AF37] [&::-webkit-details-marker]:hidden">
          <span className="min-w-0">
            <span className="block text-sm font-medium text-zinc-200">Playback details</span>
            <span className="block truncate text-xs text-zinc-400">{outputNode} · {status.purityMode ? 'Purity on' : status.isBitPerfect ? 'Raw stream' : 'OS mixer'}</span>
          </span>
          <ChevronDown aria-hidden="true" className="w-5 h-5 shrink-0 text-zinc-400 group-open:rotate-180" />
        </summary>
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1 pb-4 text-xs text-zinc-400" aria-label="Signal path">
          <span>{formatSignalSource(stream)}</span><span aria-hidden="true">→</span>
          <span className={status.purityMode ? 'text-[#D4AF37]' : ''}>{dspModeNode}</span><span aria-hidden="true">→</span>
          <span>{outputNode}</span>
        </div>
      {/* Interactive Output Device Selector */}
      <div className="w-full max-w-sm mx-auto bg-zinc-900/60 border border-zinc-800/80 rounded-2xl p-3 flex flex-col space-y-2 mb-2">
        <div className="flex items-center justify-between text-xs text-zinc-400">
          <span className="flex items-center gap-1.5 font-medium"><Speaker className="w-4 h-4 text-[#D4AF37]" />Output Device</span>
          {canRefreshOutputs && !hideOutputSelector && <button type="button" onClick={onRefreshOutputDevices} disabled={isLoadingDevices || isChangingDevice} aria-label="Refresh output devices" className="flex min-h-12 min-w-12 items-center justify-center rounded text-zinc-400 hover:text-white disabled:opacity-50">
            <RefreshCw className={`w-3.5 h-3.5 ${isLoadingDevices ? 'animate-spin' : ''}`} />
          </button>}
        </div>
        {!hideOutputSelector && <select
          aria-label="Output device"
          value={status.activeDevice || ''}
          onChange={(event) => onChangeOutputDevice(event.target.value)}
          disabled={!canRefreshOutputs || isLoadingDevices || isChangingDevice || outputDevices.length === 0 || upnpRouteLocked}
          className="w-full bg-zinc-950 border border-zinc-800 rounded-xl px-3 py-2 text-xs text-zinc-100 outline-none focus:border-[#D4AF37]/60 disabled:opacity-60"
        >
          {outputDevices.length === 0 ? <option value="">{isLoadingDevices ? 'Searching outputs…' : 'No output devices found'}</option> : null}
          {outputDevices.map((device) => <option key={device} value={device}>{device}</option>)}
        </select>}
        {!canRefreshOutputs && <p className="text-[11px] text-zinc-400">Manage this output on the playback engine.</p>}
        {canRefreshOutputs && upnpRouteLocked && <p className="text-[11px] text-zinc-500">Stop playback before switching UPnP renderers to keep the current stream uninterrupted.</p>}
        {deviceError && <p role="alert" className="text-[11px] text-rose-400">{deviceError}</p>}
        {isChangingDevice && <p className="text-[11px] text-zinc-500">Switching output…</p>}
      </div>

      {/* Purity Switch & Volume Guard */}
      <div className="w-full flex flex-col space-y-3 mb-2">
        <div className="flex items-center justify-center">
          <button
            onClick={() => onTogglePurity(!status.purityMode)}
            className={`flex items-center space-x-2 px-3 py-1 rounded-full border text-xs font-medium transition-all ${
              status.purityMode
                ? 'bg-amber-500/10 border-amber-500/30 text-[#D4AF37]'
                : 'bg-zinc-900 border-zinc-800 text-zinc-500'
            }`}
          >
            {status.purityMode ? (
              <Shield className="w-3.5 h-3.5 text-[#D4AF37]" />
            ) : (
              <ShieldAlert className="w-3.5 h-3.5 text-zinc-500" />
            )}
            <span>Purity Mode (0 dB): {status.purityMode ? 'ON' : 'OFF'}</span>
          </button>
        </div>

        <VolumeGuard
          volume={status.volume}
          isBitPerfect={status.purityMode || status.isBitPerfect}
          onVolumeChange={onVolumeChange}
        />
      </div>
      </details>
      </div>
      </div>
    </div>
  );
};
