import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  ChevronLeft,
  ChevronRight,
  Folder,
  FolderPlus,
  Loader2,
  RefreshCw,
  Trash2,
  X,
} from 'lucide-react';
import type {
  CoreBrowseEntry,
  CoreFolderScanStatus,
  CoreWatchedFolder,
} from '../../services/coreRemoteClient';

interface LibraryFoldersSheetProps {
  isOpen: boolean;
  onClose: () => void;
  onBrowseDirectory: (path: string | null) => Promise<CoreBrowseEntry[]>;
  onListFolders: () => Promise<CoreWatchedFolder[]>;
  onAddFolder: (path: string, scanMode?: 'manual' | 'startup', displayName?: string) => Promise<string>;
  onRemoveFolder: (folderId: string) => Promise<void>;
  onScanFolder: (folderId?: string) => Promise<CoreFolderScanStatus>;
  onGetScanStatus: () => Promise<CoreFolderScanStatus>;
  onScanCompleted?: () => void;
}

export const LibraryFoldersSheet: React.FC<LibraryFoldersSheetProps> = ({
  isOpen,
  onClose,
  onBrowseDirectory,
  onListFolders,
  onAddFolder,
  onRemoveFolder,
  onScanFolder,
  onGetScanStatus,
  onScanCompleted,
}) => {
  const [folders, setFolders] = useState<CoreWatchedFolder[]>([]);
  const [loadingFolders, setLoadingFolders] = useState(false);
  const [scanStatus, setScanStatus] = useState<CoreFolderScanStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busyAction, setBusyAction] = useState(false);

  const [browserOpen, setBrowserOpen] = useState(false);
  const [browseStack, setBrowseStack] = useState<(string | null)[]>([null]);
  const [entries, setEntries] = useState<CoreBrowseEntry[]>([]);
  const [loadingBrowse, setLoadingBrowse] = useState(false);

  const scanTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const clearScanTimer = useCallback(() => {
    if (scanTimerRef.current !== null) {
      clearTimeout(scanTimerRef.current);
      scanTimerRef.current = null;
    }
  }, []);

  const refreshFoldersAndStatus = useCallback(async () => {
    setLoadingFolders(true);
    setError(null);
    try {
      const [list, status] = await Promise.all([onListFolders(), onGetScanStatus()]);
      setFolders(list);
      setScanStatus(status);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to load library folders.');
    } finally {
      setLoadingFolders(false);
    }
  }, [onGetScanStatus, onListFolders]);

  const loadBrowseLevel = useCallback(
    async (targetPath: string | null) => {
      setLoadingBrowse(true);
      setError(null);
      try {
        const list = await onBrowseDirectory(targetPath);
        setEntries(list);
      } catch (err) {
        setError(err instanceof Error ? err.message : 'Unable to browse engine directory.');
      } finally {
        setLoadingBrowse(false);
      }
    },
    [onBrowseDirectory]
  );

  useEffect(() => {
    if (!isOpen) {
      clearScanTimer();
      return;
    }
    void refreshFoldersAndStatus();
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => {
      clearScanTimer();
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [clearScanTimer, isOpen, onClose, refreshFoldersAndStatus]);

  useEffect(() => {
    if (!isOpen) {
      clearScanTimer();
      return;
    }
    const isActiveScan = scanStatus?.status === 'queued' || scanStatus?.status === 'running';
    if (!isActiveScan) {
      clearScanTimer();
      return;
    }
    scanTimerRef.current = setTimeout(() => {
      void onGetScanStatus()
        .then(async (next) => {
          setScanStatus(next);
          if (next.status === 'completed' || next.status === 'idle') {
            const list = await onListFolders().catch(() => null);
            if (list) setFolders(list);
            onScanCompleted?.();
          }
        })
        .catch(() => {
          // Stop tight polling if transient error occurs
        });
    }, 2000);
    return clearScanTimer;
  }, [clearScanTimer, isOpen, onGetScanStatus, onListFolders, onScanCompleted, scanStatus?.status]);

  if (!isOpen) return null;

  const currentBrowsePath = browseStack[browseStack.length - 1] ?? null;
  const isScanActive = scanStatus?.status === 'queued' || scanStatus?.status === 'running';

  const handleOpenBrowser = () => {
    setBrowserOpen(true);
    setBrowseStack([null]);
    void loadBrowseLevel(null);
  };

  const handleDrillInto = (entry: CoreBrowseEntry) => {
    setBrowseStack((prev) => [...prev, entry.path]);
    void loadBrowseLevel(entry.path);
  };

  const handleBrowseBack = () => {
    if (browseStack.length <= 1) {
      setBrowserOpen(false);
      return;
    }
    const nextStack = browseStack.slice(0, -1);
    const parent = nextStack[nextStack.length - 1] ?? null;
    setBrowseStack(nextStack);
    void loadBrowseLevel(parent);
  };

  const handleAddAndScan = async (targetPath: string) => {
    setBusyAction(true);
    setError(null);
    try {
      const folderId = await onAddFolder(targetPath, 'manual');
      const status = await onScanFolder(folderId);
      setScanStatus(status);
      setBrowserOpen(false);
      const list = await onListFolders();
      setFolders(list);
      if (!status.deferred && (status.status === 'completed' || status.status === 'idle')) {
        onScanCompleted?.();
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Unable to add watched folder.');
    } finally {
      setBusyAction(false);
    }
  };

  const handleScanExisting = async (folderId?: string) => {
    setBusyAction(true);
    setError(null);
    try {
      const status = await onScanFolder(folderId);
      setScanStatus(status);
      if (!status.deferred && (status.status === 'completed' || status.status === 'idle')) {
        const list = await onListFolders().catch(() => null);
        if (list) setFolders(list);
        onScanCompleted?.();
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Unable to start library scan.');
    } finally {
      setBusyAction(false);
    }
  };

  const handleRemove = async (folderId: string) => {
    setBusyAction(true);
    setError(null);
    try {
      await onRemoveFolder(folderId);
      const list = await onListFolders();
      setFolders(list);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Unable to remove watched folder.');
    } finally {
      setBusyAction(false);
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Library Folders"
      className="fixed inset-0 z-50 bg-black/80 backdrop-blur-sm flex flex-col justify-end sm:justify-center sm:items-center"
    >
      <div className="w-full max-w-md bg-[#121418] border-t sm:border border-zinc-800 rounded-t-3xl sm:rounded-3xl max-h-[90vh] flex flex-col overflow-hidden shadow-2xl pb-safe">
        <div className="flex items-center justify-between px-4 py-3.5 border-b border-zinc-800/80 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <Folder className="w-5 h-5 text-[#D4AF37] shrink-0" />
            <div className="min-w-0">
              <h2 className="text-sm font-bold text-zinc-100 truncate">Library Folders</h2>
              <p className="text-[11px] text-zinc-400 truncate">
                Watched folders on this playback engine
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close library folders"
            className="min-w-[48px] min-h-[48px] -mr-2 rounded-full flex items-center justify-center text-zinc-400 hover:text-white"
          >
            <X className="w-5 h-5" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-4 flex flex-col gap-3">
          {error && (
            <div
              role="alert"
              className="rounded-xl bg-rose-500/10 border border-rose-500/35 px-3 py-2.5 text-xs text-rose-200"
            >
              {error}
            </div>
          )}

          {scanStatus && (isScanActive || scanStatus.status === 'completed' || scanStatus.deferred) && (
            <div
              role="status"
              aria-live="polite"
              className="rounded-xl bg-zinc-900/70 border border-zinc-800 px-3 py-2.5 flex items-center justify-between gap-2 text-xs"
            >
              <div className="flex items-center gap-2 min-w-0">
                {isScanActive && <Loader2 className="w-3.5 h-3.5 text-[#D4AF37] animate-spin shrink-0" />}
                <span className="text-zinc-200 truncate">
                  {scanStatus.deferred
                    ? 'Scan paused until playback stops'
                    : isScanActive
                    ? `Scanning (${scanStatus.processed} items)…`
                    : `Scan completed (${scanStatus.processed} items)`}
                </span>
              </div>
              {scanStatus.errorCount > 0 && (
                <span className="text-amber-300 font-mono text-[11px] shrink-0">
                  {scanStatus.errorCount} errors
                </span>
              )}
            </div>
          )}

          {!browserOpen ? (
            <>
              <div className="flex items-center justify-between">
                <span className="text-xs font-semibold text-zinc-300">
                  Watched Folders ({folders.length})
                </span>
                <button
                  type="button"
                  onClick={handleOpenBrowser}
                  disabled={busyAction}
                  className="min-h-[40px] px-3 rounded-xl bg-[#D4AF37] text-zinc-950 font-semibold text-xs flex items-center gap-1.5 disabled:opacity-50"
                >
                  <FolderPlus className="w-3.5 h-3.5" />
                  <span>Add Folder</span>
                </button>
              </div>

              {loadingFolders && folders.length === 0 ? (
                <div className="py-8 flex items-center justify-center text-xs text-zinc-500">
                  Loading watched folders…
                </div>
              ) : folders.length === 0 ? (
                <div className="rounded-2xl bg-zinc-900/45 border border-zinc-800/80 p-4 text-center text-xs text-zinc-400">
                  No watched folders configured yet. Tap Add Folder to browse mounted roots on the engine.
                </div>
              ) : (
                <div className="flex flex-col gap-2">
                  {folders.map((folder) => (
                    <div
                      key={folder.id}
                      className="rounded-2xl bg-zinc-900/50 border border-zinc-800/80 p-3 flex flex-col gap-2"
                    >
                      <div className="min-w-0">
                        <div className="flex items-center justify-between gap-2">
                          <span className="text-xs font-semibold text-zinc-100 truncate">
                            {folder.displayName}
                          </span>
                          <span
                            className={`text-[10px] font-mono ${
                              folder.online ? 'text-emerald-400' : 'text-amber-400'
                            }`}
                          >
                            {folder.online ? `${folder.trackCount} tracks` : 'Offline'}
                          </span>
                        </div>
                        <p className="text-[11px] font-mono text-zinc-500 truncate mt-0.5">
                          {folder.path}
                        </p>
                      </div>
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          onClick={() => void handleScanExisting(folder.id)}
                          disabled={busyAction || isScanActive}
                          className="flex-1 min-h-[38px] rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-200 text-xs font-medium flex items-center justify-center gap-1.5 disabled:opacity-50"
                        >
                          <RefreshCw className={`w-3.5 h-3.5 ${isScanActive ? 'animate-spin' : ''}`} />
                          <span>Scan</span>
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleRemove(folder.id)}
                          disabled={busyAction || isScanActive}
                          aria-label={`Remove ${folder.displayName}`}
                          className="min-h-[38px] px-3 rounded-xl bg-zinc-900 border border-zinc-800 hover:border-rose-500/40 text-zinc-400 hover:text-rose-300 text-xs font-medium flex items-center justify-center gap-1.5 disabled:opacity-50"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                          <span>Remove</span>
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </>
          ) : (
            <div className="flex flex-col gap-3">
              <div className="flex items-center justify-between gap-2">
                <button
                  type="button"
                  onClick={handleBrowseBack}
                  className="min-h-[38px] px-2.5 rounded-xl bg-zinc-800 text-zinc-200 text-xs font-medium flex items-center gap-1"
                >
                  <ChevronLeft className="w-4 h-4" />
                  <span>{browseStack.length <= 1 ? 'Folders' : 'Up'}</span>
                </button>
                <span className="text-[11px] font-mono text-zinc-400 truncate flex-1 text-right">
                  {currentBrowsePath ?? 'Authorized Roots'}
                </span>
              </div>

              {currentBrowsePath && (
                <button
                  type="button"
                  onClick={() => void handleAddAndScan(currentBrowsePath)}
                  disabled={busyAction}
                  className="min-h-[44px] w-full rounded-xl bg-[#D4AF37] text-zinc-950 font-bold text-xs flex items-center justify-center gap-2 disabled:opacity-50"
                >
                  <FolderPlus className="w-4 h-4" />
                  <span>Add &amp; Scan This Folder</span>
                </button>
              )}

              {loadingBrowse ? (
                <div className="py-8 flex items-center justify-center text-xs text-zinc-500">
                  Browsing directories…
                </div>
              ) : entries.length === 0 ? (
                <div className="rounded-2xl bg-zinc-900/45 border border-zinc-800/80 p-4 text-center text-xs text-zinc-400">
                  No subdirectories found here.
                </div>
              ) : (
                <div className="flex flex-col gap-1.5">
                  {entries.map((entry) => (
                    <div
                      key={entry.path}
                      className="rounded-xl bg-zinc-900/50 border border-zinc-800/80 px-3 py-2 flex items-center justify-between gap-2"
                    >
                      <button
                        type="button"
                        onClick={() => handleDrillInto(entry)}
                        className="flex-1 min-w-0 min-h-[36px] flex items-center gap-2 text-left"
                      >
                        <Folder className="w-4 h-4 text-[#D4AF37] shrink-0" />
                        <span className="text-xs text-zinc-100 truncate">{entry.name}</span>
                        <ChevronRight className="w-3.5 h-3.5 text-zinc-500 ml-auto shrink-0" />
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleAddAndScan(entry.path)}
                        disabled={busyAction || entry.isWatched}
                        className="min-h-[36px] px-2.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-200 text-[11px] font-semibold disabled:opacity-45 shrink-0"
                      >
                        {entry.isWatched ? 'Watched' : 'Add'}
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
