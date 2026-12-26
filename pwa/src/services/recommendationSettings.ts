import { isNativeAndroid, nativeRecommendationRequest } from '../platform/cadenceBridge';

export const RECOMMENDATION_HOST_STORAGE_KEY = 'cadence.recommendation.host.v1';
const RECOMMENDATION_TOKEN_STORAGE_KEY = 'cadence.recommendation.query-token.v1';

export function readRecommendationToken(origin: string): string {
  try {
    const saved = JSON.parse(window.localStorage.getItem(RECOMMENDATION_TOKEN_STORAGE_KEY) || 'null');
    return saved?.origin === origin && typeof saved.token === 'string' ? saved.token : '';
  } catch { return ''; }
}

export function writeRecommendationToken(origin: string, token: string): void {
  try {
    if (!origin || !token.trim()) window.localStorage.removeItem(RECOMMENDATION_TOKEN_STORAGE_KEY);
    else window.localStorage.setItem(RECOMMENDATION_TOKEN_STORAGE_KEY, JSON.stringify({ origin, token: token.trim() }));
  } catch { /* Storage may be unavailable. */ }
}
export const RECOMMENDATION_CERT_FP_STORAGE_KEY = 'cadence.recommendation.cert_fp.v1';
export const RECOMMENDATION_HOST_CHANGED_EVENT = 'cadence:recommendation-host-changed';
export const RECOMMENDATION_VOICE_LANG_STORAGE_KEY = 'cadence.recommendation.voice_lang.v1';
export const RECOMMENDATION_VOICE_LANG_CHANGED_EVENT = 'cadence:recommendation-voice-lang-changed';
export const DEFAULT_RECOMMENDATION_PORT = 8443;

export type RecommendationVoiceLanguage = '' | 'ta' | 'en';

function emitRecommendationVoiceLanguageChanged(language: RecommendationVoiceLanguage): void {
  try {
    if (typeof window !== 'undefined' && typeof window.dispatchEvent === 'function') {
      window.dispatchEvent(
        new CustomEvent(RECOMMENDATION_VOICE_LANG_CHANGED_EVENT, { detail: { language } }),
      );
    }
  } catch {
    // Ignore event dispatch errors in restricted environments.
  }
}

export function readRecommendationVoiceLanguage(): RecommendationVoiceLanguage {
  return 'en';
}

export function writeRecommendationVoiceLanguage(
  _language: string,
): RecommendationVoiceLanguage {
  const normalized: RecommendationVoiceLanguage = 'en';
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem(RECOMMENDATION_VOICE_LANG_STORAGE_KEY, normalized);
    }
  } catch {
    // Ignore storage write failures.
  }
  emitRecommendationVoiceLanguageChanged(normalized);
  return normalized;
}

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

function normalizeFingerprint(fp: string): string {
  return fp.replace(/[:\-]/g, '').trim().toLowerCase();
}

export function clearRecommendationCertFingerprint(): void {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.removeItem(RECOMMENDATION_CERT_FP_STORAGE_KEY);
    }
  } catch {
    // Ignore storage removal failures.
  }
}

export function readRecommendationCertFingerprint(origin: string): string {
  const target = origin.trim();
  if (!target) return '';
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      const raw = window.localStorage.getItem(RECOMMENDATION_CERT_FP_STORAGE_KEY);
      if (!raw) return '';
      const parsed = JSON.parse(raw) as { origin?: unknown; fingerprint?: unknown };
      if (
        typeof parsed?.origin === 'string' &&
        parsed.origin.trim() === target &&
        typeof parsed?.fingerprint === 'string'
      ) {
        return normalizeFingerprint(parsed.fingerprint);
      }
    }
  } catch {
    // Ignore storage read or parse failures.
  }
  return '';
}

export function writeRecommendationCertFingerprint(origin: string, fingerprint: string): void {
  const target = origin.trim();
  const normalized = normalizeFingerprint(fingerprint);
  if (!target || !normalized) {
    clearRecommendationCertFingerprint();
    return;
  }
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem(
        RECOMMENDATION_CERT_FP_STORAGE_KEY,
        JSON.stringify({ origin: target, fingerprint: normalized }),
      );
    }
  } catch {
    // Ignore storage write failures.
  }
}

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

export function writeRecommendationHost(rawInput: string, token?: string): string {
  const trimmed = rawInput.trim();
  if (!trimmed) {
    try {
      if (typeof window !== 'undefined' && window.localStorage) {
        window.localStorage.removeItem(RECOMMENDATION_HOST_STORAGE_KEY);
      }
    } catch {
      // Ignore storage write failures.
    }
    clearRecommendationCertFingerprint();
    writeRecommendationToken('', '');
    emitRecommendationHostChanged('');
    return '';
  }

  const normalized = normalizeRecommendationHost(trimmed);
  const previous = readRecommendationHost();
  if (previous !== normalized) {
    clearRecommendationCertFingerprint();
    writeRecommendationToken('', '');
  }
  if (token?.trim()) writeRecommendationToken(normalized, token);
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

export function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer);
  const chunkSize = 8192;
  let binary = '';
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const slice = bytes.subarray(i, Math.min(i + chunkSize, bytes.length));
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

function createAbortError(): Error {
  if (typeof DOMException === 'function') {
    return new DOMException('Aborted', 'AbortError');
  }
  const err = new Error('Aborted');
  err.name = 'AbortError';
  return err;
}

function getHeaderValue(headers: Record<string, string> | undefined, targetName: string): string | undefined {
  if (!headers) return undefined;
  const lower = targetName.toLowerCase();
  for (const [k, v] of Object.entries(headers)) {
    if (k.toLowerCase() === lower) {
      return v;
    }
  }
  return undefined;
}

export interface PostRecommendationOptions {
  body?: string | ArrayBuffer;
  headers?: Record<string, string>;
  signal?: AbortSignal;
  timeoutMs?: number;
  allowTofu?: boolean;
}

export async function postRecommendation<T = Record<string, unknown>>(
  hostOrigin: string,
  path: string,
  options: PostRecommendationOptions = {},
): Promise<T> {
  const url = new URL(hostOrigin.trim());
  if (url.protocol !== 'https:' || url.href !== url.origin + '/') {
    throw new Error('Enter the HTTPS origin of your Recommendation Engine.');
  }

  const cleanPath = path.trim().replace(/^\/+/, '').replace(/^v1\//, '');
  const endpoint = `${url.origin}/v1/${cleanPath}`;
  const { body, headers, signal, timeoutMs, allowTofu } = options;
  const token = readRecommendationToken(url.origin);
  const contentType =
    getHeaderValue(headers, 'Content-Type') ??
    (typeof body === 'string' ? 'application/json' : 'application/octet-stream');

  if (isNativeAndroid()) {
    if (signal?.aborted) {
      throw createAbortError();
    }
    const savedFp = readRecommendationCertFingerprint(url.origin);
    const effectiveAllowTofu = Boolean(allowTofu) || !savedFp;
    const fingerprint = allowTofu ? '' : savedFp;

    const nativeHeaders: Record<string, string> = { ...(headers ?? {}) };
    if (token) nativeHeaders.Authorization = `Bearer ${token}`;
    if (!getHeaderValue(nativeHeaders, 'Origin')) {
      nativeHeaders.Origin =
        typeof window !== 'undefined' &&
        window.location?.origin &&
        window.location.origin !== 'null'
          ? window.location.origin
          : 'https://localhost';
    }

    const res = await nativeRecommendationRequest({
      url: endpoint,
      method: 'POST',
      headers: nativeHeaders,
      body: typeof body === 'string' ? body : undefined,
      bodyBase64: body instanceof ArrayBuffer ? arrayBufferToBase64(body) : undefined,
      contentType,
      fingerprint,
      allowTofu: effectiveAllowTofu,
      timeoutMs,
    });

    if (signal?.aborted) {
      throw createAbortError();
    }

    if (!res.ok && res.status === 0) {
      if (res.errorKind === 'cert_mismatch') {
        throw new Error(
          'Recommendation Engine certificate changed. Open Settings and tap Save & Test to re-trust.',
        );
      }
      if (res.errorKind === 'cert_untrusted') {
        throw new Error(
          'Recommendation Engine certificate is not trusted. Open Settings and tap Save & Test.',
        );
      }
      if (res.errorKind === 'timeout') {
        throw new Error(
          'Connection timed out. Check that the Recommendation Engine is running and port 8443 is reachable.',
        );
      }
      throw new Error(res.errorMessage || 'Could not reach Recommendation Engine.');
    }

    let data: Record<string, unknown> = {};
    if (res.body) {
      try {
        data = JSON.parse(res.body) as Record<string, unknown>;
      } catch {
        data = {};
      }
    }
    if (!res.ok) {
      throw new Error(typeof data.error === 'string' ? data.error : `HTTP ${res.status}`);
    }
    if (res.observedFingerprint && (!savedFp || allowTofu)) {
      writeRecommendationCertFingerprint(url.origin, res.observedFingerprint);
    }
    return data as T;
  }

  const response = await fetch(endpoint, {
    method: 'POST',
    body,
    signal,
    credentials: 'omit',
    redirect: 'error',
    referrerPolicy: 'no-referrer',
    headers: {
      'Content-Type': contentType,
      ...headers,
      ...(token ? { Authorization: `Bearer ${token}` } : {}),
    },
  });
  const data = (await response.json().catch(() => ({}))) as Record<string, unknown>;
  if (!response.ok) {
    throw new Error(
      typeof data.error === 'string' ? data.error : 'Check the Recommendation Engine connection.',
    );
  }
  return data as T;
}

export async function pairRecommendationService(
  hostOrigin: string,
  signal?: AbortSignal,
  options?: { allowTofu?: boolean },
): Promise<{ library: string; voice: boolean; llm: boolean }> {
  const data = await postRecommendation<{
    library?: unknown;
    voice?: unknown;
    llm?: unknown;
    error?: string;
  }>(hostOrigin, 'pair', {
    signal,
    timeoutMs: 15000,
    allowTofu: options?.allowTofu,
  });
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
