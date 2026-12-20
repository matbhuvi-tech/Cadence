export const RECOMMENDATION_HOST_STORAGE_KEY = 'cadence.recommendation.host.v1';
export const RECOMMENDATION_HOST_CHANGED_EVENT = 'cadence:recommendation-host-changed';
export const DEFAULT_RECOMMENDATION_PORT = 8443;

function emitRecommendationHostChanged(origin: string): void {
  try {
    if (typeof window !== 'undefined' && typeof window.dispatchEvent === 'function') {
      window.dispatchEvent(new CustomEvent(RECOMMENDATION_HOST_CHANGED_EVENT, { detail: { origin } }));
    }
  } catch {
    // Ignore event dispatch errors in restricted environments.
  }
}

const INVALID_HOST_ERROR =
  'Enter a valid IP address or host (e.g. 192.168.1.50 or https://192.168.1.50:8443).';

export function normalizeRecommendationHost(input: string): string {
  const trimmed = input.trim().replace(/\/+$/, '');
  if (!trimmed) return '';

  const hasScheme = /^https?:\/\//i.test(trimmed);
  const candidate = hasScheme ? trimmed : `https://${trimmed}`;

  let url: URL;
  try {
    url = new URL(candidate);
  } catch {
    throw new Error(INVALID_HOST_ERROR);
  }

  if (
    (url.protocol !== 'https:' && url.protocol !== 'http:') ||
    url.username ||
    url.password ||
    url.pathname !== '/' ||
    url.search ||
    url.hash
  ) {
    throw new Error(INVALID_HOST_ERROR);
  }

  if (url.protocol === 'https:' && url.port === '') {
    url.port = String(DEFAULT_RECOMMENDATION_PORT);
  }

  return url.origin;
}

export function readRecommendationHost(): string {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      return window.localStorage.getItem(RECOMMENDATION_HOST_STORAGE_KEY)?.trim() ?? '';
    }
  } catch {
    // Ignore storage read failures.
  }
  return '';
}

export function writeRecommendationHost(rawInput: string): string {
  const trimmed = rawInput.trim();
  if (!trimmed) {
    try {
      if (typeof window !== 'undefined' && window.localStorage) {
        window.localStorage.removeItem(RECOMMENDATION_HOST_STORAGE_KEY);
      }
    } catch {
      // Ignore storage write failures.
    }
    emitRecommendationHostChanged('');
    return '';
  }

  const normalized = normalizeRecommendationHost(trimmed);
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem(RECOMMENDATION_HOST_STORAGE_KEY, normalized);
    }
  } catch {
    // Ignore storage write failures.
  }
  emitRecommendationHostChanged(normalized);
  return normalized;
}

export function formatRecommendationHostDisplay(origin: string): string {
  const trimmed = origin.trim();
  if (!trimmed) return '';
  try {
    const url = new URL(trimmed);
    if (url.protocol === 'https:' && url.port === String(DEFAULT_RECOMMENDATION_PORT)) {
      return url.hostname;
    }
    return url.origin;
  } catch {
    return trimmed;
  }
}

export async function pairRecommendationService(
  hostOrigin: string,
  signal?: AbortSignal,
): Promise<{ library: string; voice: boolean; llm: boolean }> {
  const url = new URL(hostOrigin.trim());
  if (url.protocol !== 'https:' || url.href !== url.origin + '/') {
    throw new Error('Enter the HTTPS origin of your Windows Recommendation PC.');
  }
  const response = await fetch(`${url.origin}/v1/pair`, {
    method: 'POST',
    signal,
    credentials: 'omit',
    redirect: 'error',
    referrerPolicy: 'no-referrer',
    headers: { 'Content-Type': 'application/octet-stream' },
  });
  const data = (await response.json()) as { library?: unknown; voice?: unknown; llm?: unknown; error?: string };
  if (!response.ok) {
    throw new Error(data.error || 'Check the Windows recommendation connection.');
  }
  const library = typeof data.library === 'string' && data.library.trim() ? data.library.trim() : '';
  if (!library) {
    throw new Error('Recommendation service did not return a library ID.');
  }
  return {
    library,
    voice: Boolean(data.voice),
    llm: Boolean(data.llm),
  };
}
