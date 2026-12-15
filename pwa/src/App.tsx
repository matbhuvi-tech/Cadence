import { useState, useEffect, useRef, useMemo } from 'react';
import type { PluginListenerHandle } from '@capacitor/core';
import { RefreshCw, AlertTriangle, Speaker } from 'lucide-react';
import { useRemoteSocket } from './hooks/useRemoteSocket';
import { useMediaSession } from './hooks/useMediaSession';
import { useCatalogData } from './hooks/useCatalogData';
import { TopHeader } from './components/Navigation/TopHeader';
import { TabBar, TabId } from './components/Navigation/TabBar';
import { MiniPlayer } from './components/Navigation/MiniPlayer';
import { NowPlayingView } from './components/NowPlaying/NowPlayingView';
import { HomeView } from './components/Home/HomeView';
import { MusicRequest } from './MusicRequest';
import { CatalogView } from './components/Catalog/CatalogView';
import { AlbumModal } from './components/Catalog/AlbumModal';
import { SearchView, type SearchScope } from './components/Search/SearchView';
import { projectCoreCatalogToReleases } from './services/coreRemoteClient';
import { QueueView } from './components/Queue/QueueView';
import { PairingView } from './components/Connection/PairingView';
import { DiagnosticsSheet } from './components/Connection/DiagnosticsSheet';
import { LibraryFoldersSheet } from './components/Connection/LibraryFoldersSheet';
import { CapApp, isNativeAndroid } from './platform/cadenceBridge';
import type { DbRelease } from './types/remote';

interface ToastState {
  id: number;
  message: string;
  onUndo?: () => void;
}

export function App() {
  const [activeTab, setActiveTab] = useState<TabId>('library');
  const [isQueueOpen, setIsQueueOpen] = useState<boolean>(false);
  const [isNowPlayingOpen, setIsNowPlayingOpen] = useState<boolean>(false);
  const [isDiagnosticsOpen, setIsDiagnosticsOpen] = useState<boolean>(false);
  const [isFoldersOpen, setIsFoldersOpen] = useState<boolean>(false);
  const [showSwitchingPairing, setShowSwitchingPairing] = useState<boolean>(false);
  const [showLeaveCorePrompt, setShowLeaveCorePrompt] = useState<boolean>(false);
  const [selectedRelease, setSelectedRelease] = useState<DbRelease | null>(null);
  const [librarySelectedRelease, setLibrarySelectedRelease] = useState<DbRelease | null>(null);
  const [searchQuery, setSearchQuery] = useState<string>('');
  const [searchScope, setSearchScope] = useState<SearchScope>('all');
  const [libraryArtistFilter, setLibraryArtistFilter] = useState<string | null>(null);
  const [toast, setToast] = useState<ToastState | null>(null);

  const isNowPlayingOpenRef = useRef(isNowPlayingOpen);
  const isDiagnosticsOpenRef = useRef(isDiagnosticsOpen);
  const isFoldersOpenRef = useRef(isFoldersOpen);
  const showSwitchingPairingRef = useRef(showSwitchingPairing);
  const isQueueOpenRef = useRef(isQueueOpen);
  const selectedReleaseRef = useRef(selectedRelease);

  useEffect(() => {
    isNowPlayingOpenRef.current = isNowPlayingOpen;
    isDiagnosticsOpenRef.current = isDiagnosticsOpen;
    isFoldersOpenRef.current = isFoldersOpen;
    showSwitchingPairingRef.current = showSwitchingPairing;
    isQueueOpenRef.current = isQueueOpen;
    selectedReleaseRef.current = selectedRelease;
  }, [isNowPlayingOpen, isDiagnosticsOpen, isFoldersOpen, showSwitchingPairing, isQueueOpen, selectedRelease]);

  const {
    activeProfile,
    baseUrl,
    token,
    setToken,
    selectServerProfile,
    clearServerProfile,
    leaveCoreAndClear,
    trustObservedCertificate,
    coreSnapshot,
    coreCatalogTracks,
    outputLabel,
    lockScreenControls,
    setLockScreenControls,
    status,
    queue,
    isConnected,
    isConnecting,
    error,
    connectionDiagnostic,
    runDiagnostics,
    probeAlternateEndpoints,
    retryConnection,
    outputDevices,
    isLoadingDevices,
    isChangingDevice,
    deviceError,
    canRefreshOutputs,
    conflictEvent,
    setConflictEvent,
    pendingCoreJump,
    deviceUnavailableEvent,
    setDeviceUnavailableEvent,
    refreshOutputDevices,
    changeOutputDevice,
    canManageFolders,
    browseCoreDirectory,
    listCoreFolders,
    addCoreFolder,
    removeCoreFolder,
    scanCoreFolder,
    getCoreFolderScanStatus,
    activeUpnpRendererId,
    getCoreRendererPacing,
    saveCoreRendererPacing,
    getLastCommandError,
    playPause,
    nextTrack,
    prevTrack,
    seek,
    setVolume,
    togglePurity,
    playTrack,
    playRelease,
    playTrackInRelease,
    queueTrack,
    queuePreview,
    queueSession,
    queueRelease,
    jumpToQueueIndex,
    removeFromQueue,
    removeAlbum,
    clearQueue,
  } = useRemoteSocket();
  const isLoadingTrack = coreSnapshot?.playback.activity === 'loading';

  // Project flat Core catalog tracks into Releases + per-release tracklists for full Library/Search parity
  const coreCatalog = useMemo(
    () => projectCoreCatalogToReleases(coreCatalogTracks),
    [coreCatalogTracks]
  );

  const sharedCatalog = useCatalogData({
    enabled: Boolean(activeProfile),
    token,
    baseUrl,
    engineKind: activeProfile?.engineKind,
    coreReleases: activeProfile?.engineKind === 'core' ? coreCatalog.releases : undefined,
    coreCatalogAvailable: activeProfile?.engineKind !== 'core' || coreSnapshot !== null,
    coreCatalogIncomplete:
      activeProfile?.engineKind === 'core' && Boolean(coreSnapshot?.catalog.nextCursor),
    coreCatalogLoading: activeProfile?.engineKind === 'core' && isConnecting,
    onRefreshCoreCatalog: activeProfile?.engineKind === 'core' ? retryConnection : undefined,
  });

  useEffect(() => {
    setSelectedRelease(null);
    setLibrarySelectedRelease(null);
    setLibraryArtistFilter(null);
  }, [sharedCatalog.cacheKey]);

  // Browser fallback MediaSession (no-op on native Android where CadenceMediaService handles lock screen)
  useMediaSession({
    status,
    token,
    baseUrl,
    onPlayPause: playPause,
    onNextTrack: nextTrack,
    onPrevTrack: prevTrack,
    onSeek: seek,
  });

  // Android hardware Back button integration for overlays & sheets
  useEffect(() => {
    if (!isNativeAndroid()) return;
    let handle: PluginListenerHandle | null = null;
    let mounted = true;
    void CapApp.addListener('backButton', ({ canGoBack }) => {
      const request = document.querySelector<HTMLDialogElement>('#music-request[open]');
      if (request) { request.close(); return; }
      if (showSwitchingPairingRef.current) {
        setShowSwitchingPairing(false);
      } else if (isFoldersOpenRef.current) {
        setIsFoldersOpen(false);
      } else if (isDiagnosticsOpenRef.current) {
        setIsDiagnosticsOpen(false);
      } else if (isNowPlayingOpenRef.current) {
        if (window.history.state?.modal === 'now-playing') {
          window.history.back();
        } else {
          setIsNowPlayingOpen(false);
        }
      } else if (isQueueOpenRef.current) {
        setIsQueueOpen(false);
      } else if (selectedReleaseRef.current) {
        setSelectedRelease(null);
      } else if (canGoBack) {
        window.history.back();
      } else {
        void CapApp.exitApp();
      }
    }).then((h) => {
      if (!mounted) {
        void h.remove();
      } else {
        handle = h;
      }
    });
    return () => {
      mounted = false;
      if (handle) {
        void handle.remove();
      }
    };
  }, []);

  // Auto-dismiss toast after 4.5 seconds
  useEffect(() => {
    if (!toast) return;
    const timer = setTimeout(() => {
      setToast(null);
    }, 4500);
    return () => clearTimeout(timer);
  }, [toast]);

  const showToast = (message: string, onUndo?: () => void) => {
    setToast({
      id: Date.now(),
      message,
      onUndo,
    });
  };

  const handleOpenRelease = (release: DbRelease) => {
    sharedCatalog.recordOpenedRelease(release.id);
    setSelectedRelease(release);
  };

  const handleSelectTab = (tab: TabId) => {
    setIsQueueOpen(false);
    setSelectedRelease(null);
    setActiveTab(tab);
  };

  // Pairing / Engine Discovery Screen when unpaired or switching engines
  if (!activeProfile || showSwitchingPairing) {
    return (
      <PairingView
        onPaired={(profile) => {
          selectServerProfile(profile);
          setShowSwitchingPairing(false);
        }}
        onCancel={activeProfile ? () => setShowSwitchingPairing(false) : undefined}
        activeEngineLabel={activeProfile?.label}
        activeEngineKind={activeProfile?.engineKind}
        isActivePlaybackRunning={status.isPlaying || status.isPaused}
        onSwitchWithCoreDisposition={async (profile, disposition) => {
          const ok = await leaveCoreAndClear(disposition);
          if (ok) {
            selectServerProfile(profile);
            setShowSwitchingPairing(false);
          }
        }}
      />
    );
  }

  const upcomingQueueCount =
    (status.isPlaying || status.isPaused || isLoadingTrack) && queue.items.length > 0
      ? Math.max(0, queue.items.length - 1)
      : queue.items.length;

  const activeTrackPath =
    status.isPlaying || status.isPaused ? (status.currentFile ?? null) : null;
  const isPlaybackPlaying = status.isPlaying && !status.isPaused;
  const coreTracksByRelease =
    activeProfile.engineKind === 'core' ? coreCatalog.tracksByRelease : undefined;

  return (
    <div className="flex h-full min-h-0 w-full flex-col overflow-hidden bg-[#0D0E11] text-zinc-100 select-none">
      {/* Top Header with Up Next & Engine Status */}
      <TopHeader
        status={status}
        isConnected={isConnected}
        isConnecting={isConnecting}
        serverLabel={activeProfile.label}
        engineKind={activeProfile.engineKind}
        outputLabel={outputLabel}
        queueCount={upcomingQueueCount}
        isQueueOpen={isQueueOpen}
        onToggleQueue={() => setIsQueueOpen((prev) => !prev)}
        onOpenDiagnostics={() => setIsDiagnosticsOpen(true)}
      />

      {/* Network / Offline Notice Banner with Diagnostics & Retry */}
      {error && !isConnected && !isConnecting && (
        <div
          role="status"
          aria-live="polite"
          className="bg-rose-950/45 border-b border-rose-900/60 px-3 py-1.5 flex items-center justify-between gap-2 text-xs text-rose-200 shrink-0"
        >
          <button
            type="button"
            onClick={() => setIsDiagnosticsOpen(true)}
            className="min-w-0 flex-1 text-left underline decoration-rose-400/40 underline-offset-2"
          >
            {activeProfile.engineKind === 'core' ? error : connectionDiagnostic?.title || error}
          </button>
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => setShowSwitchingPairing(true)}
              className="px-2.5 py-1 rounded bg-zinc-900/80 hover:bg-zinc-800 text-zinc-200 font-medium"
            >
              Choose engine
            </button>
            <button
              type="button"
              onClick={retryConnection}
              className="flex items-center space-x-1 px-2.5 py-1 rounded bg-rose-900/70 hover:bg-rose-800 text-rose-100 font-medium"
            >
              <RefreshCw className="w-3 h-3" />
              <span>Reconnect</span>
            </button>
          </div>
        </div>
      )}

      {activeTab === 'home' && isConnected && coreSnapshot && activeProfile.engineKind === 'core' &&
        <MusicRequest key={JSON.stringify([coreSnapshot.engineId, coreSnapshot.libraryId])}
          snapshot={coreSnapshot} enqueue={queuePreview} submitSession={queueSession} />}
      {/* Adaptive Workspace: Left Rail (Tablet/Desktop) + Main Destination */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        <TabBar activeTab={activeTab} onSelectTab={handleSelectTab} variant="rail" />

        <main className="relative flex min-h-0 flex-1 flex-col overflow-hidden">
          <div className={activeTab === 'home' ? 'flex min-h-0 flex-1 flex-col' : 'hidden'}>
            <HomeView
              releases={sharedCatalog.releases}
              recentReleaseIds={sharedCatalog.recentReleaseIds}
              status={status}
              queue={queue}
              token={token}
              baseUrl={baseUrl}
              engineKind={activeProfile.engineKind}
              loading={sharedCatalog.loading}
              loadError={sharedCatalog.loadError}
              catalogAvailable={sharedCatalog.catalogAvailable}
              catalogIncomplete={sharedCatalog.catalogIncomplete}
              onRetry={() => sharedCatalog.refresh(true)}
              onOpenRelease={handleOpenRelease}
              onOpenNowPlaying={() => setIsNowPlayingOpen(true)}
              onOpenQueue={() => setIsQueueOpen(true)}
              onOpenLibrary={() => handleSelectTab('library')}
              onManageFolders={canManageFolders ? () => setIsFoldersOpen(true) : undefined}
            />
          </div>

          <div className={activeTab === 'library' ? 'flex min-h-0 flex-1 flex-col' : 'hidden'}>
            <CatalogView
              token={token}
              baseUrl={baseUrl}
              engineKind={activeProfile.engineKind}
              sharedCatalog={sharedCatalog}
              coreTracksByRelease={coreTracksByRelease}
              activeTrackPath={activeTrackPath}
              isPlaybackPlaying={isPlaybackPlaying}
              selectedRelease={activeTab === 'library' && !isQueueOpen ? librarySelectedRelease : null}
              onSelectRelease={setLibrarySelectedRelease}
              artistFilter={libraryArtistFilter}
              onChangeArtistFilter={setLibraryArtistFilter}
              onPlayRelease={playRelease}
              onQueueRelease={queueRelease}
              onPlayTrack={playTrack}
              onPlayTrackInRelease={playTrackInRelease}
              onQueueTrack={queueTrack}
              onTriggerToast={showToast}
              getLastCommandError={getLastCommandError}
              onManageFolders={canManageFolders ? () => setIsFoldersOpen(true) : undefined}
            />
          </div>

          <div className={activeTab === 'search' ? 'flex min-h-0 flex-1 flex-col' : 'hidden'}>
            <SearchView
              releases={sharedCatalog.releases}
              coreTracksByRelease={coreTracksByRelease}
              engineKind={activeProfile.engineKind}
              token={token}
              baseUrl={baseUrl}
              loading={sharedCatalog.loading}
              loadError={sharedCatalog.loadError}
              catalogAvailable={sharedCatalog.catalogAvailable}
              catalogIncomplete={sharedCatalog.catalogIncomplete}
              query={searchQuery}
              onChangeQuery={setSearchQuery}
              scope={searchScope}
              onChangeScope={setSearchScope}
              onRetry={() => sharedCatalog.refresh(true)}
              onOpenRelease={handleOpenRelease}
              onOpenArtistInLibrary={(artist) => {
                setLibraryArtistFilter(artist);
                setSelectedRelease(null);
                setLibrarySelectedRelease(null);
                setIsQueueOpen(false);
                setActiveTab('library');
              }}
              onPlayTrack={playTrack}
              onQueueTrack={queueTrack}
              onTriggerToast={showToast}
              getLastCommandError={getLastCommandError}
            />
          </div>

          {/* Up Next Overlay preserving destination scroll/query state underneath */}
          {isQueueOpen && (
            <section
              aria-label="Up Next"
              className="absolute inset-0 z-20 flex flex-col bg-[#0D0E11]"
            >
              <QueueView
                queue={queue}
                status={status}
                conflictMessage={conflictEvent}
                pendingEntryId={pendingCoreJump}
                isLoadingTrack={isLoadingTrack}
                onClose={() => setIsQueueOpen(false)}
                onClearConflict={() => setConflictEvent(null)}
                onResumePlayback={playPause}
                onJumpToIndex={jumpToQueueIndex}
                onRemoveFromQueue={removeFromQueue}
                onRemoveAlbum={removeAlbum}
                onClearQueue={clearQueue}
              />
            </section>
          )}
        </main>
      </div>

      {/* Album Detail Modal when opened from Home or Search */}
      {activeTab !== 'library' && !isQueueOpen && (
        <AlbumModal
          release={selectedRelease}
          token={token}
          baseUrl={baseUrl}
          engineKind={activeProfile.engineKind}
          preloadedTracks={
            selectedRelease && coreTracksByRelease
              ? coreTracksByRelease.get(selectedRelease.id)
              : undefined
          }
          activeTrackPath={activeTrackPath}
          isPlaybackPlaying={isPlaybackPlaying}
          onClose={() => setSelectedRelease(null)}
          onPlayRelease={playRelease}
          onQueueRelease={queueRelease}
          onPlayTrack={playTrack}
          onPlayTrackInRelease={playTrackInRelease}
          onQueueTrack={queueTrack}
          onTriggerToast={showToast}
          getLastCommandError={getLastCommandError}
        />
      )}

      {/* Non-blocking Transient Action Toast with [Undo] */}
      {toast && (
        <div className="fixed bottom-24 left-4 right-4 z-[60] bg-zinc-900/95 border border-amber-500/30 text-zinc-100 px-4 py-2.5 rounded-2xl shadow-xl flex items-center justify-between backdrop-blur-md animate-in fade-in slide-in-from-bottom-2 duration-200">
          <span className="text-xs font-medium line-clamp-2">{toast.message}</span>
          {toast.onUndo && (
            <button
              type="button"
              onClick={() => {
                toast.onUndo?.();
                setToast(null);
              }}
              className="ml-3 px-2.5 py-1 rounded-lg bg-amber-500/20 text-[#D4AF37] font-semibold text-xs hover:bg-amber-500/30 active:scale-95 transition-all shrink-0"
            >
              Undo
            </button>
          )}
        </div>
      )}

      {/* Floating Mini-Player (Collapsible to zero height when stopped) */}
      <MiniPlayer
        status={status}
        isLoadingTrack={isLoadingTrack}
        onExpand={() => setIsNowPlayingOpen(true)}
        onPlayPause={playPause}
      />

      {/* Bottom Navigation Tab Bar (Phone / Compact viewports) */}
      <TabBar activeTab={activeTab} onSelectTab={handleSelectTab} variant="bottom" />

      {/* Full Sheet NowPlaying Modal Overlay */}
      {isNowPlayingOpen && (
        <div className="fixed inset-0 z-50 bg-[#0D0E11] flex flex-col animate-in fade-in slide-in-from-bottom-6 duration-200">
          <NowPlayingView
            status={status}
            token={token}
            baseUrl={baseUrl}
            engineKind={activeProfile.engineKind}
            onClose={() => setIsNowPlayingOpen(false)}
            onPlayPause={playPause}
            onNextTrack={nextTrack}
            onPrevTrack={prevTrack}
            onSeek={seek}
            onVolumeChange={setVolume}
            onTogglePurity={togglePurity}
            outputDevices={outputDevices}
            isLoadingDevices={isLoadingDevices}
            isChangingDevice={isChangingDevice}
            deviceError={deviceError}
            canRefreshOutputs={canRefreshOutputs}
            onChangeOutputDevice={changeOutputDevice}
            onRefreshOutputDevices={refreshOutputDevices}
          />
        </div>
      )}

      {/* Connection Diagnostics & Android Remote Settings Sheet */}
      <DiagnosticsSheet
        isOpen={isDiagnosticsOpen}
        onClose={() => setIsDiagnosticsOpen(false)}
        activeProfile={activeProfile}
        output={coreSnapshot?.output ?? null}
        isConnected={isConnected}
        isConnecting={isConnecting}
        connectionDiagnostic={connectionDiagnostic}
        lockScreenControls={lockScreenControls}
        onToggleLockScreenControls={setLockScreenControls}
        onRunDiagnostics={runDiagnostics}
        onProbeAlternateEndpoints={probeAlternateEndpoints}
        onRetryConnection={retryConnection}
        onUpdatePin={setToken}
        onTrustFingerprint={trustObservedCertificate}
        onSwitchDesktop={() => {
          setIsDiagnosticsOpen(false);
          setShowSwitchingPairing(true);
        }}
        onDisconnectDesktop={() => {
          setIsDiagnosticsOpen(false);
          if (activeProfile.engineKind === 'core' && (status.isPlaying || status.isPaused)) {
            setShowLeaveCorePrompt(true);
            return;
          }
          clearServerProfile();
        }}
        canManageFolders={canManageFolders}
        onOpenLibraryFolders={() => {
          setIsDiagnosticsOpen(false);
          setIsFoldersOpen(true);
        }}
        activeUpnpRendererId={activeUpnpRendererId}
        activeOutputLabel={outputLabel}
        outputDevices={outputDevices}
        isLoadingDevices={isLoadingDevices}
        isChangingDevice={isChangingDevice}
        deviceError={deviceError}
        canRefreshOutputs={canRefreshOutputs}
        onChangeOutputDevice={changeOutputDevice}
        onRefreshOutputDevices={refreshOutputDevices}
        isPlaybackBusy={status.isPlaying || status.isPaused || isLoadingTrack}
        onGetRendererPacing={getCoreRendererPacing}
        onSaveRendererPacing={saveCoreRendererPacing}
      />

      <LibraryFoldersSheet
        isOpen={isFoldersOpen}
        onClose={() => setIsFoldersOpen(false)}
        onBrowseDirectory={browseCoreDirectory}
        onListFolders={listCoreFolders}
        onAddFolder={addCoreFolder}
        onRemoveFolder={removeCoreFolder}
        onScanFolder={scanCoreFolder}
        onGetScanStatus={getCoreFolderScanStatus}
        onScanCompleted={() => {
          void sharedCatalog.refresh(true);
        }}
      />

      {showLeaveCorePrompt && (
        <div className="fixed inset-0 z-50 bg-black/80 backdrop-blur-sm flex items-end sm:items-center justify-center p-4">
          <div className="w-full max-w-sm rounded-3xl bg-[#14171D] border border-zinc-800 p-5 flex flex-col gap-3 shadow-2xl">
            <h3 className="text-sm font-bold text-zinc-100">
              {`Leave ${activeProfile.label}?`}
            </h3>
            <p className="text-xs text-zinc-400 leading-relaxed">
              Playback is active on Cadence Core. Choose whether to leave Core playing or stop it before disconnecting this remote.
            </p>
            <div className="flex flex-col gap-2">
              <button
                type="button"
                onClick={() => {
                  setShowLeaveCorePrompt(false);
                  void leaveCoreAndClear('leave_core_playing');
                }}
                className="min-h-[44px] rounded-xl bg-zinc-800 text-zinc-100 text-xs font-semibold"
              >
                Keep Core playing
              </button>
              <button
                type="button"
                onClick={() => {
                  setShowLeaveCorePrompt(false);
                  void leaveCoreAndClear('stop_before_switch');
                }}
                className="min-h-[44px] rounded-xl bg-[#D4AF37] text-zinc-950 text-xs font-bold"
              >
                Stop Core playback
              </button>
              <button
                type="button"
                onClick={() => setShowLeaveCorePrompt(false)}
                className="min-h-[40px] rounded-xl text-zinc-400 text-xs"
              >
                Cancel
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Hardware Device Disconnection Alert Sheet */}
      {deviceUnavailableEvent && (
        <div className="fixed inset-0 z-50 bg-black/80 backdrop-blur-sm flex items-end sm:items-center justify-center p-4 animate-in fade-in duration-200">
          <div className="bg-[#14161C] border border-zinc-800 rounded-3xl p-5 w-full max-w-sm flex flex-col gap-4 shadow-2xl">
            <div className="flex items-center space-x-3">
              <div className="w-10 h-10 rounded-2xl bg-rose-500/10 border border-rose-500/20 flex items-center justify-center text-rose-400 shrink-0">
                <AlertTriangle className="w-5 h-5" />
              </div>
              <div>
                <h3 className="font-semibold text-sm text-zinc-100">Output Device Disconnected</h3>
                <p className="text-xs text-zinc-400 font-mono mt-0.5 truncate">
                  {deviceUnavailableEvent.deviceName}
                </p>
              </div>
            </div>

            <p className="text-xs text-zinc-400 leading-relaxed">
              The audio endpoint was disconnected or powered down. Bit-perfect playback was safely halted to prevent audio glitching or rogue OS mixer fallback.
            </p>

            <div className="flex flex-col gap-2">
              {deviceUnavailableEvent.availableDevices.length > 0 && (
                <button
                  type="button"
                  onClick={() => {
                    const fallback = deviceUnavailableEvent.availableDevices[0];
                    changeOutputDevice(fallback);
                    setDeviceUnavailableEvent(null);
                  }}
                  className="w-full py-2.5 px-4 rounded-xl bg-[#D4AF37] text-zinc-950 font-semibold text-xs active:scale-95 transition-all flex items-center justify-center space-x-1.5"
                >
                  <Speaker className="w-4 h-4" />
                  <span>Switch to {deviceUnavailableEvent.availableDevices[0]}</span>
                </button>
              )}
              <button
                type="button"
                onClick={() => {
                  refreshOutputDevices();
                  changeOutputDevice(deviceUnavailableEvent.deviceName);
                  setDeviceUnavailableEvent(null);
                }}
                className="w-full py-2.5 px-4 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-200 font-medium text-xs active:scale-95 transition-all"
              >
                Reconnect &amp; Retry
              </button>
              <button
                type="button"
                onClick={() => setDeviceUnavailableEvent(null)}
                className="w-full py-2 px-4 rounded-xl bg-transparent text-zinc-500 hover:text-zinc-300 text-xs active:scale-95 transition-all"
              >
                Stop &amp; Dismiss
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

export default App;
