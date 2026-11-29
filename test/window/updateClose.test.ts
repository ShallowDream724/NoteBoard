import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { performWindowClose, startEventListeners, stopEventListeners } from '@/features/window/windowManager';
import { useWindowStore } from '@/stores/windowStore';
import { useDocumentStore } from '@/stores/documentStore';

const mock = vi.hoisted(() => ({
  listeners: new Map<string, (event: { payload: string }) => void>(),
  approve: vi.fn().mockResolvedValue(undefined),
  close: vi.fn().mockResolvedValue(undefined),
  stash: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'nb-test' }) }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (name: string, handler: (event: { payload: string }) => void, options: { target: string }) => {
    expect(options.target).toBe('nb-test');
    mock.listeners.set(name, handler);
    return () => mock.listeners.delete(name);
  },
}));
vi.mock('@/core/ipc/events', () => ({
  onCloseRequested: vi.fn().mockResolvedValue(() => {}),
  onFocusTab: vi.fn().mockResolvedValue(() => {}),
  onDragDrop: vi.fn().mockResolvedValue(() => {}),
}));
vi.mock('@/core/ipc/commands', () => ({ resolveUpdateClose: mock.approve, closeWindow: mock.close }));
vi.mock('@/app/bootCoordinator', () => ({ subscribeTransferEvents: vi.fn().mockResolvedValue([]) }));
vi.mock('@/features/staging/stagingManager', () => ({ stashPendingDocuments: mock.stash }));
vi.mock('@/core/perf/reportWebSpans', () => ({ reportWebSpans: vi.fn().mockResolvedValue(undefined) }));
vi.mock('@/features/session/closedWindowSession', () => ({ saveCurrentWindowSnapshot: vi.fn().mockResolvedValue(undefined) }));

const key = 'C:\\fixture\\notes.md';

beforeEach(async () => {
  vi.clearAllMocks();
  useWindowStore.setState({ tabs: [], activeKey: null, pendingCloseKeys: [], transferringKeys: [], isWindowClosing: false });
  useDocumentStore.setState({ documents: new Map() });
  await startEventListeners();
});

afterEach(() => {
  emit('cancelled');
  stopEventListeners();
});

function emit(phase: 'requested' | 'cancelled' | 'committing'): void {
  mock.listeners.get(`nb://update-close-${phase}`)?.({ payload: 'test-attempt' });
}

function seedDirtyDocument(): void {
  useDocumentStore.getState().upsertFromPayload({
    key, displayName: 'notes.md', dirPath: 'C:\\fixture', kind: 'markdown', language: 'markdown',
    content: 'unsaved', encoding: 'utf8', eol: 'lf', size: 7, mtime: 1, readonly: false,
  });
  useDocumentStore.getState().updateBaseline(key, '', 1, 0);
  useWindowStore.getState().openTab({
    key, displayName: 'notes.md', path: key, kind: 'markdown', language: 'markdown', isDirty: true,
    isPreview: false, viewMode: 'visual', externalStatus: null, isDetached: false,
  });
}

it('cancellation by another window preserves approved dirty documents and staged copies', async () => {
  seedDirtyDocument();
  emit('requested');
  await vi.waitFor(() => expect(useWindowStore.getState().pendingCloseKeys).toEqual([key]));

  const discard = vi.fn().mockResolvedValue(undefined);
  await performWindowClose('nb-test', true, 'test-attempt', { acceptedDirtyKeys: [key], commit: discard });
  expect(mock.approve).toHaveBeenCalledWith('test-attempt', true);
  emit('cancelled');

  expect(discard).not.toHaveBeenCalled();
  expect(mock.close).not.toHaveBeenCalled();
  expect(useDocumentStore.getState().getDocument(key)?.content).toBe('unsaved');
  expect(useWindowStore.getState().isWindowClosing).toBe(false);
});

it('defers discard until the commit request after all approvals', async () => {
  seedDirtyDocument();
  emit('requested');
  await vi.waitFor(() => expect(useWindowStore.getState().pendingCloseKeys).toEqual([key]));

  const discard = vi.fn().mockResolvedValue(undefined);
  await performWindowClose('nb-test', true, 'test-attempt', { acceptedDirtyKeys: [key], commit: discard });
  expect(discard).not.toHaveBeenCalled();

  emit('committing');
  await vi.waitFor(() => expect(mock.approve).toHaveBeenCalledTimes(2));
  expect(discard).toHaveBeenCalledOnce();
  expect(mock.close).not.toHaveBeenCalled();
});

it('rejects the update close request while the window is transferring a document', async () => {
  seedDirtyDocument();
  useWindowStore.getState().enterTransfer(key);
  emit('requested');
  await vi.waitFor(() => expect(mock.approve).toHaveBeenCalledWith('test-attempt', false));
  expect(mock.stash).not.toHaveBeenCalled();
  expect(mock.close).not.toHaveBeenCalled();
});
