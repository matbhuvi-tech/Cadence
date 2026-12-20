import { afterEach, describe, expect, test, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { useRecommendationAvailability } from './useRecommendationAvailability';
import {
  RECOMMENDATION_HOST_STORAGE_KEY,
  writeRecommendationHost,
} from '../services/recommendationSettings';

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.removeItem(RECOMMENDATION_HOST_STORAGE_KEY);
});

describe('useRecommendationAvailability (Mobile PWA)', () => {
  test('stays unpaired with zero network calls when host is not configured', () => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    const { result } = renderHook(() =>
      useRecommendationAvailability({ enabled: true, coreLibraryId: 'lib-1' }),
    );

    expect(result.current.paired).toBe(false);
    expect(result.current.status).toBe('unconfigured');
    expect(fetchMock).not.toHaveBeenCalled();
  });

  test('reveals availability only after /v1/pair succeeds and hides on clear', async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ library: 'lib-1', voice: true, llm: false }),
    });
    vi.stubGlobal('fetch', fetchMock);

    const { result } = renderHook(() =>
      useRecommendationAvailability({ enabled: true, coreLibraryId: 'lib-1' }),
    );
    expect(result.current.paired).toBe(false);

    act(() => {
      writeRecommendationHost('192.168.1.50');
    });

    await waitFor(() => expect(result.current.paired).toBe(true));
    expect(result.current.voiceAvailable).toBe(true);
    expect(result.current.llmAvailable).toBe(false);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(fetchMock.mock.calls[0]?.[0]).toBe('https://192.168.1.50:8443/v1/pair');

    act(() => {
      writeRecommendationHost('');
    });

    await waitFor(() => expect(result.current.paired).toBe(false));
    expect(result.current.status).toBe('unconfigured');
  });

  test('stays hidden when /v1/pair returns error status', async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: false,
      json: async () => ({ error: 'Check token' }),
    });
    vi.stubGlobal('fetch', fetchMock);
    window.localStorage.setItem(RECOMMENDATION_HOST_STORAGE_KEY, 'https://192.168.1.50:8443');

    const { result } = renderHook(() =>
      useRecommendationAvailability({ enabled: true, coreLibraryId: 'lib-1' }),
    );

    await waitFor(() => expect(result.current.status).toBe('unavailable'));
    expect(result.current.paired).toBe(false);
  });
});
