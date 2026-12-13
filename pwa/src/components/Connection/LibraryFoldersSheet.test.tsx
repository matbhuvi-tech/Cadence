import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { LibraryFoldersSheet } from './LibraryFoldersSheet';
import type { CoreBrowseEntry, CoreFolderScanStatus, CoreWatchedFolder } from '../../services/coreRemoteClient';

function makeFolder(overrides: Partial<CoreWatchedFolder> = {}): CoreWatchedFolder {
  return {
    id: 'f-1',
    path: '/mnt/tamil',
    displayName: 'tamil',
    scanMode: 'manual',
    lastScannedAt: null,
    trackCount: 120,
    online: true,
    ...overrides,
  };
}

function makeScanStatus(overrides: Partial<CoreFolderScanStatus> = {}): CoreFolderScanStatus {
  return {
    status: 'idle',
    folderId: null,
    path: null,
    processed: 0,
    errorCount: 0,
    errors: [],
    deferred: false,
    ...overrides,
  };
}

describe('LibraryFoldersSheet', () => {
  it('browses directories, adds and scans a folder, polls until idle, and notifies completion', async () => {
    const user = userEvent.setup();
    const folders: CoreWatchedFolder[] = [];
    const onListFolders = vi.fn(async () => [...folders]);
    const onBrowseDirectory = vi.fn(async (path: string | null): Promise<CoreBrowseEntry[]> => {
      if (!path) {
        return [{ name: 'mnt', path: '/mnt', isDir: true, readable: true, isWatched: false }];
      }
      return [{ name: 'tamil', path: '/mnt/tamil', isDir: true, readable: true, isWatched: false }];
    });
    const onAddFolder = vi.fn(async (path: string) => {
      folders.push(makeFolder({ id: 'f-tamil', path, displayName: 'tamil', trackCount: 0 }));
      return 'f-tamil';
    });
    const onScanFolder = vi.fn(async (folderId?: string) =>
      makeScanStatus({ status: 'completed', folderId: folderId ?? null, path: '/mnt/tamil', processed: 24 })
    );
    const onGetScanStatus = vi.fn(async () => makeScanStatus());
    const onRemoveFolder = vi.fn(async () => undefined);
    const onScanCompleted = vi.fn();

    render(
      <LibraryFoldersSheet
        isOpen
        onClose={vi.fn()}
        onBrowseDirectory={onBrowseDirectory}
        onListFolders={onListFolders}
        onAddFolder={onAddFolder}
        onRemoveFolder={onRemoveFolder}
        onScanFolder={onScanFolder}
        onGetScanStatus={onGetScanStatus}
        onScanCompleted={onScanCompleted}
      />
    );

    await screen.findByText(/No watched folders configured yet/i);

    await user.click(screen.getByRole('button', { name: /Add Folder/i }));
    await screen.findByText('mnt');
    await user.click(screen.getByRole('button', { name: /mnt/i }));
    await screen.findByText('tamil');

    await user.click(screen.getByRole('button', { name: /^Add$/i }));

    await waitFor(() => {
      expect(onAddFolder).toHaveBeenCalledWith('/mnt/tamil', 'manual');
      expect(onScanFolder).toHaveBeenCalledWith('f-tamil');
      expect(onScanCompleted).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByText(/Scan completed \(24 items\)/i)).toBeInTheDocument();
  });

  it('removes a watched folder and surfaces deferred_until_idle error copy', async () => {
    const user = userEvent.setup();
    const initialFolders = [makeFolder()];
    const onListFolders = vi
      .fn<() => Promise<CoreWatchedFolder[]>>()
      .mockResolvedValueOnce(initialFolders)
      .mockResolvedValueOnce([])
      .mockResolvedValueOnce(initialFolders);
    const onRemoveFolder = vi.fn(async () => undefined);
    const onScanFolder = vi.fn(async () => {
      throw new Error('Wait until playback stops and the 30s disk cooldown finishes.');
    });

    render(
      <LibraryFoldersSheet
        isOpen
        onClose={vi.fn()}
        onBrowseDirectory={vi.fn(async () => [])}
        onListFolders={onListFolders}
        onAddFolder={vi.fn(async () => 'f-1')}
        onRemoveFolder={onRemoveFolder}
        onScanFolder={onScanFolder}
        onGetScanStatus={vi.fn(async () => makeScanStatus())}
      />
    );

    await screen.findByText('/mnt/tamil');
    await user.click(screen.getByRole('button', { name: /^Scan$/i }));
    expect(await screen.findByRole('alert')).toHaveTextContent(
      /Wait until playback stops and the 30s disk cooldown finishes\./i
    );

    await user.click(screen.getByRole('button', { name: /Remove tamil/i }));
    await waitFor(() => {
      expect(onRemoveFolder).toHaveBeenCalledWith('f-1');
    });
  });
});
