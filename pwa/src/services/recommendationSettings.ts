export const RECOMMENDATION_HOST_STORAGE_KEY = 'cadence.recommendation.host.v1';
export const DEFAULT_RECOMMENDATION_PORT = 8443;

const INVALID_HOST_ERROR =
  'Enter a valid IP address or host (e.g. 192.168.1.120 or https://192.168.1.120:8443).';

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
