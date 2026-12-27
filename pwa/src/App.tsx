import { useState, useEffect, useRef, useMemo } from 'react';
import type { PluginListenerHandle } from '@capacitor/core';
import { RefreshCw, AlertTriangle, Speaker } from 'lucide-react';
import { useRemoteSocket } from './hooks/useRemoteSocket';
import { useMediaSession } from './hooks/useMediaSession';
import { useCatalogData } from './hooks/useCatalogData';
import { useRecommendationAvailability } from './hooks/useRecommendationAvailability';
import { TopHeader } from './components/Navigation/TopHeader';
import { TabBar, TabId } from './components/Navigation/TabBar';
import { MiniPlayer } from './components/Navigation/MiniPlayer';
import { NowPlayingView } from './components/NowPlaying/NowPlayingView';
import { MoreLikeThisView } from './components/NowPlaying/MoreLikeThisView';
import { HomeView } from './components/Home/HomeView';
import { MusicRequest, SavedMixesPanel, shouldAutoExecutePreview, type Preview, type RecTrack } from './MusicRequest';
import { deleteCachedMix, loadCachedMixes, type CachedMix } from './services/cachedMixes';
import { postRecommendation, readRecommendationHost } from './services/recommendationSettings';
import type { SortBy } from './components/Catalog/catalogFilters';
import { CatalogView } from './components/Catalog/CatalogView';
import { AlbumModal } from './components/Catalog/AlbumModal';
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
  onNotThis?: () => void;
}

export function App() {
  const [activeTab, setActiveTab] = useState<TabId>('library');
  const [isQueueOpen, setIsQueueOpen] = useState<boolean>(false);
  const [isNowPlayingOpen, setIsNowPlayingOpen] = useState<boolean>(false);
  const [moreLikeThisSeed, setMoreLikeThisSeed] = useState<{ id: string; title: string } | null>(null);
  const [isDiagnosticsOpen, setIsDiagnosticsOpen] = useState<boolean>(false);
  const [isFoldersOpen, setIsFoldersOpen] = useState<boolean>(false);
  const [showSwitchingPairing, setShowSwitchingPairing] = useState<boolean>(false);
  const [showLeaveCorePrompt, setShowLeaveCorePrompt] = useState<boolean>(false);
  const [selectedRelease, setSelectedRelease] = useState<DbRelease | null>(null);
  const [librarySelectedRelease, setLibrarySelectedRelease] = useState<DbRelease | null>(null);
  const [libraryArtistFilter, setLibraryArtistFilter] = useState<string | null>(null);
  const [librarySearchQuery, setLibrarySearchQuery] = useState<string>('');
  const [librarySortBy, setLibrarySortBy] = useState<SortBy>('year_desc');
  const [aiSearchFilter, setAiSearchFilter] = useState<{
    query: string;
    trackIds: Set<string>;
    fallbackTracks: RecTrack[];
    version: number;
  } | null>(null);
  const [isSavedMixesOpen, setIsSavedMixesOpen] = useState<boolean>(false);
  const [savedMixes, setSavedMixes] = useState<CachedMix[]>([]);
  const [savedMixBusy, setSavedMixBusy] = useState<string>('');
  const [savedMixMsg, setSavedMixMsg] = useState<string>('');
  const [toast, setToast] = useState<ToastState | null>(null);

  const isNowPlayingOpenRef = useRef(isNowPlayingOpen);
  const moreLikeThisSeedRef = useRef(moreLikeThisSeed);
  const isDiagnosticsOpenRef = useRef(isDiagnosticsOpen);
  const isFoldersOpenRef = useRef(isFoldersOpen);
  const showSwitchingPairingRef = useRef(showSwitchingPairing);
  const isQueueOpenRef = useRef(isQueueOpen);
  const selectedReleaseRef = useRef(selectedRelease);

  useEffect(() => {
    isNowPlayingOpenRef.current = isNowPlayingOpen;
    moreLikeThisSeedRef.current = moreLikeThisSeed;
    isDiagnosticsOpenRef.current = isDiagnosticsOpen;
    isFoldersOpenRef.current = isFoldersOpen;
    showSwitchingPairingRef.current = showSwitchingPairing;
    isQueueOpenRef.current = isQueueOpen;
    selectedReleaseRef.current = selectedRelease;
  }, [isNowPlayingOpen, moreLikeThisSeed, isDiagnosticsOpen, isFoldersOpen, showSwitchingPairing, isQueueOpen, selectedRelease]);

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
    coreCatalogTracks, searchCoreTracks, loadFullCatalog, resultSelection,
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
    getArtworkVersion,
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
  const recAvailability = useRecommendationAvailability({
    enabled: Boolean(isConnected && coreSnapshot && activeProfile?.engineKind === 'core'),
    coreLibraryId: coreSnapshot?.libraryId ?? null,
  });

  useEffect(() => {
    if (!recAvailability.paired && moreLikeThisSeed) {
      setMoreLikeThisSeed(null);
    }
  }, [recAvailability.paired, moreLikeThisSeed]);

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
    setLibrarySearchQuery('');
    setAiSearchFilter(null);
    setLibrarySortBy('year_desc');
  }, [sharedCatalog.cacheKey]);

  useEffect(() => {
    if (coreSnapshot?.libraryId) {
      setSavedMixes(loadCachedMixes(coreSnapshot.libraryId));
    } else {
      setSavedMixes([]);
    }
  }, [coreSnapshot?.libraryId, isSavedMixesOpen]);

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
      } else if (moreLikeThisSeedRef.current) {
        setMoreLikeThisSeed(null);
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

  // Auto-dismiss toast after 5 seconds
  useEffect(() => {
    if (!toast) return;
    const timer = setTimeout(() => {
      setToast(null);
    }, 5000);
    return () => clearTimeout(timer);
  }, [toast]);

  const showToast = (message: string, onUndo?: () => void, onNotThis?: () => void) => {
    setToast({
      id: Date.now(),
      message,
      onUndo,
      onNotThis,
    });
  };

  const handleOpenRelease = (release: DbRelease) => {
    sharedCatalog.recordOpenedRelease(release.id);
    setSelectedRelease(release);
  };

  const handleSelectTab = (tab: TabId) => {
    setIsQueueOpen(false);
    setSelectedRelease(null);
    if (tab === 'search') {
      setLibrarySelectedRelease(null);
      setActiveTab('library');
      requestAnimationFrame(() => document.getElementById('remote-library-search')?.focus());
    } else setActiveTab(tab);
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
              getArtworkVersion={getArtworkVersion}
              loading={sharedCatalog.loading}
              loadError={sharedCatalog.loadError}
              catalogAvailable={sharedCatalog.catalogAvailable}
              catalogIncomplete={sharedCatalog.catalogIncomplete}
              onRetry={() => sharedCatalog.refresh(true)}
              onOpenRelease={handleOpenRelease}
              onOpenNowPlaying={() => setIsNowPlayingOpen(true)}
              onOpenQueue={() => setIsQueueOpen(true)}
              onOpenLibrary={() => handleSelectTab('library')}
              savedMixesCount={activeProfile.engineKind === 'core' ? savedMixes.length : 0}
              onOpenSavedMixes={() => {
                if (coreSnapshot?.libraryId) setSavedMixes(loadCachedMixes(coreSnapshot.libraryId));
                setSavedMixMsg('');
                setIsSavedMixesOpen(true);
              }}
              onManageFolders={canManageFolders ? () => setIsFoldersOpen(true) : undefined}
            />
          </div>

          <div className={activeTab === 'library' ? 'flex min-h-0 flex-1 flex-col' : 'hidden'}>
            <CatalogView
              key={sharedCatalog.cacheKey}
              searchPage={activeProfile.engineKind === "core" && activeProfile.capabilities?.includes("catalog.paged_search") && sharedCatalog.catalogIncomplete ? searchCoreTracks : undefined}
              searchQuery={librarySearchQuery}
              onSearchQueryChange={(q) => {
                setLibrarySearchQuery(q);
                if (!q.trim()) setAiSearchFilter(null);
              }}
              aiMatchedTrackIds={
                aiSearchFilter && librarySearchQuery.trim() && librarySearchQuery.trim() === aiSearchFilter.query.trim()
                  ? aiSearchFilter.trackIds
                  : null
              }
              aiFallbackTracks={aiSearchFilter?.fallbackTracks}
              aiFilterVersion={aiSearchFilter?.version ?? 0}
              sortBy={librarySortBy}
              onChangeSortBy={setLibrarySortBy}
              onSubmitNaturalSearch={
                isConnected && coreSnapshot && activeProfile.engineKind === 'core' && recAvailability.paired
                  ? async (queryText) => {
                      const recHost = readRecommendationHost();
                      if (!recHost) return;
                      try {
                        const current = coreSnapshot.queue.entries.find(e => e.entryId === coreSnapshot.queue.currentEntryId);
                        const data = await postRecommendation<Preview>(recHost, 'query', {
                          body: JSON.stringify({
                            version: 1,
                            text: queryText,
                            current: current?.trackId,
                            exclude: [],
                          }),
                          timeoutMs: 60000,
                        });
                        const allTracks = [...data.results, ...(data.other_editions ?? [])];
                        const ids = Array.from(new Set(allTracks.map(r => r.id)));
                        setLibrarySelectedRelease(null);
                        setLibraryArtistFilter(null);
                        setLibrarySearchQuery(queryText);
                        setLibrarySortBy('year_desc');
                        setAiSearchFilter(prev =>
                          ids.length > 0
                            ? {
                                query: queryText,
                                trackIds: new Set(ids),
                                fallbackTracks: allTracks,
                                version: (prev?.version ?? 0) + 1,
                              }
                            : null,
                        );
                        if (shouldAutoExecutePreview(data) && data.library === coreSnapshot.libraryId && ids.length > 0) {
                          const execMode = data.action === 'queue_append' ? 'append' : data.action === 'play_next' ? 'play_next' : 'play_now';
                          await queueSession(coreSnapshot, data.results.map(r => r.id), { mode: execMode });
                        }
                      } catch {
                        // Keep local search active if recommendation query fails.
                      }
                    }
                  : undefined
              }
              loadFullCatalog={loadFullCatalog}
              resultSelection={activeProfile.engineKind === 'core' ? resultSelection : undefined}
              askMusic={
                isConnected && coreSnapshot && activeProfile.engineKind === 'core' && recAvailability.paired
                  ? query => (
                      <MusicRequest
                        key={JSON.stringify([coreSnapshot.engineId, coreSnapshot.libraryId])}
                        libraryQuery={query}
                        snapshot={coreSnapshot}
                        enqueue={queuePreview}
                        submitSession={queueSession}
                        onApplySearchFilter={({ query: resolvedQuery, response, trackIds, sortBy }) => {
                          setActiveTab('library');
                          setLibrarySelectedRelease(null);
                          setLibraryArtistFilter(null);
                          setLibrarySearchQuery(resolvedQuery);
                          setLibrarySortBy(sortBy);
                          setAiSearchFilter(prev =>
                            trackIds.length > 0
                              ? {
                                  query: resolvedQuery,
                                  trackIds: new Set(trackIds),
                                  fallbackTracks: [...response.results, ...(response.other_editions ?? [])],
                                  version: (prev?.version ?? 0) + 1,
                                }
                              : null,
                          );
                          if (trackIds.length === 0) {
                            requestAnimationFrame(() => {
                              const input = document.getElementById('remote-library-search') as HTMLInputElement | null;
                              input?.focus();
                            });
                          }
                        }}
                        onTriggerToast={showToast}
                        onOpenSettings={() => setIsDiagnosticsOpen(true)}
                      />
                    )
                  : undefined
              }
              token={token}
              baseUrl={baseUrl}
              engineKind={activeProfile.engineKind}
              getArtworkVersion={getArtworkVersion}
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
          getArtworkVersion={getArtworkVersion}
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
          <span className="text-xs font-medium line-clamp-2 flex-1">{toast.message}</span>
          <div className="ml-3 flex items-center gap-1.5 shrink-0">
            {toast.onUndo && (
              <button
                type="button"
                onClick={() => {
                  toast.onUndo?.();
                  setToast(null);
                }}
                className="px-2.5 py-1 rounded-lg bg-amber-500/20 text-[#D4AF37] font-semibold text-xs hover:bg-amber-500/30 active:scale-95 transition-all"
              >
                Undo
              </button>
            )}
            {toast.onNotThis && (
              <button
                type="button"
                onClick={() => {
                  toast.onNotThis?.();
                  setToast(null);
                }}
                className="px-2.5 py-1 rounded-lg bg-zinc-800 text-zinc-200 font-medium text-xs hover:bg-zinc-700 active:scale-95 transition-all"
              >
                Not this?
              </button>
            )}
          </div>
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
          {moreLikeThisSeed && coreSnapshot ? (
            <MoreLikeThisView
              seedTrackId={moreLikeThisSeed.id}
              seedTitle={moreLikeThisSeed.title}
              snapshot={coreSnapshot}
              status={status}
              token={token}
              baseUrl={baseUrl}
              engineKind={activeProfile.engineKind}
              getArtworkVersion={getArtworkVersion}
              submitSession={queueSession}
              enqueue={queuePreview}
              onBack={() => setMoreLikeThisSeed(null)}
              onPlayPause={playPause}
              onOpenSettings={() => {
                setMoreLikeThisSeed(null);
                setIsNowPlayingOpen(false);
                setIsDiagnosticsOpen(true);
              }}
              onTriggerToast={showToast}
            />
          ) : (
            <NowPlayingView
              status={status}
              token={token}
              baseUrl={baseUrl}
              engineKind={activeProfile.engineKind}
              getArtworkVersion={getArtworkVersion}
              onClose={() => {
                setMoreLikeThisSeed(null);
                setIsNowPlayingOpen(false);
              }}
              onOpenQueue={() => {
                setMoreLikeThisSeed(null);
                setIsNowPlayingOpen(false);
                setIsQueueOpen(true);
              }}
              onOpenMoreLikeThis={
                isConnected && coreSnapshot && activeProfile.engineKind === 'core' && recAvailability.paired
                  ? () => {
                      const currentEntry = coreSnapshot.queue.entries.find(
                        (e) => e.entryId === coreSnapshot.queue.currentEntryId
                      );
                      const seedId = currentEntry?.trackId;
                      if (!seedId) {
                        showToast('Play a track first to find similar songs.');
                        return;
                      }
                      const title =
                        status.streamInfo?.title ||
                        coreSnapshot.catalog.tracks.find((t) => t.id === seedId)?.title ||
                        'Now Playing';
                      setMoreLikeThisSeed({ id: seedId, title });
                    }
                  : undefined
              }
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
          )}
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

      {/* Offline Saved Mixes Dialog (accessible from Home when cached mixes exist) */}
      {isSavedMixesOpen && coreSnapshot && (
        <div className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-end sm:items-center justify-center p-4">
          <div className="w-full max-w-md rounded-3xl bg-[#14171D] border border-zinc-800 p-5 flex flex-col gap-3 shadow-2xl">
            <div className="flex items-center justify-between">
              <h2 className="text-sm font-semibold text-zinc-100">Saved mixes</h2>
              <button
                type="button"
                onClick={() => setIsSavedMixesOpen(false)}
                className="min-h-9 rounded-lg px-3 text-xs text-zinc-400 hover:text-white"
              >
                Close
              </button>
            </div>
            <SavedMixesPanel
              snapshot={coreSnapshot}
              cachedMixes={savedMixes}
              busy={savedMixBusy}
              message={savedMixMsg}
              onDeleteMix={(id) => setSavedMixes(deleteCachedMix(coreSnapshot.libraryId, id))}
              onSubmitTracks={async (tracks, mode) => {
                setSavedMixBusy(mode === 'replace' ? 'Replacing…' : 'Adding…');
                try {
                  const res = await queueSession(coreSnapshot, tracks.map(t => t.id), { mode });
                  if (res.ok) {
                    setSavedMixMsg(mode === 'replace' ? 'Queue replaced.' : `Added ${tracks.length} tracks to queue.`);
                    return true;
                  }
                  setSavedMixMsg(res.error || 'Could not update queue.');
                  return false;
                } finally {
                  setSavedMixBusy('');
                }
              }}
            />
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
