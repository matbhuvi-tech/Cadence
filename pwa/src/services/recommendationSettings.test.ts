import { beforeEach, describe, expect, it, vi } from 'vitest';

const mockIsNativeAndroid = vi.fn(() => false);
const mockNativeRecommendationRequest = vi.fn();

vi.mock('../platform/cadenceBridge', () => ({
  isNativeAndroid: () => mockIsNativeAndroid(),
  nativeRecommendationRequest: (opts: unknown) => mockNativeRecommendationRequest(opts),
}));

import {
  RECOMMENDATION_CERT_FP_STORAGE_KEY,
  RECOMMENDATION_VOICE_LANG_STORAGE_KEY,
  pairRecommendationService,
  postRecommendation,
  readRecommendationCertFingerprint,
  readRecommendationToken,
  readRecommendationVoiceLanguage,
  writeRecommendationCertFingerprint,
  writeRecommendationHost,
  writeRecommendationVoiceLanguage,
} from './recommendationSettings';

describe('recommendationSettings TLS pinning & transport', () => {
  const origin = 'https://192.168.1.120:8443';
  const fp1 = '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef';
  const fp2 = 'fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210';

  beforeEach(() => {
    window.localStorage.clear();
    mockIsNativeAndroid.mockReset();
    mockIsNativeAndroid.mockReturnValue(false);
    mockNativeRecommendationRequest.mockReset();
    vi.restoreAllMocks();
  });

  it('scopes stored certificate fingerprint to origin and clears on host change or clear', () => {
    writeRecommendationHost('192.168.1.120');
    writeRecommendationCertFingerprint(origin, '01:23:45:67:89:AB:CD:EF-0123456789abcdef0123456789abcdef0123456789abcdef');
    expect(readRecommendationCertFingerprint(origin)).toBe(fp1);
    expect(readRecommendationCertFingerprint('https://192.168.1.50:8443')).toBe('');

    // Re-saving same host preserves pin
    writeRecommendationHost('https://192.168.1.120:8443');
    expect(readRecommendationCertFingerprint(origin)).toBe(fp1);

    // Changing host clears pin
    writeRecommendationHost('192.168.1.50');
    expect(window.localStorage.getItem(RECOMMENDATION_CERT_FP_STORAGE_KEY)).toBeNull();
    expect(readRecommendationCertFingerprint(origin)).toBe('');

    // Clearing host clears pin
    writeRecommendationCertFingerprint('https://192.168.1.50:8443', fp2);
    writeRecommendationHost('');
    expect(window.localStorage.getItem(RECOMMENDATION_CERT_FP_STORAGE_KEY)).toBeNull();
  });

  it('scopes the query token to the engine and forwards it on Android', async () => {
    writeRecommendationHost(origin, 'query-secret');
    expect(readRecommendationToken(origin)).toBe('query-secret');
    expect(readRecommendationToken('https://192.168.1.50:8443')).toBe('');
    mockIsNativeAndroid.mockReturnValue(true);
    mockNativeRecommendationRequest.mockResolvedValue({ ok: true, status: 200, body: JSON.stringify({ library: 'demo' }), observedFingerprint: fp1 });
    await pairRecommendationService(origin);
    expect(mockNativeRecommendationRequest).toHaveBeenCalledWith(expect.objectContaining({ headers: expect.objectContaining({ Authorization: 'Bearer query-secret' }) }));
    writeRecommendationHost('192.168.1.50');
    expect(readRecommendationToken(origin)).toBe('');
    writeRecommendationHost(origin, 'another-token');
    writeRecommendationHost('');
    expect(readRecommendationToken(origin)).toBe('');
  });

  it('always defaults and normalizes spoken voice recognition language to English', () => {
    expect(readRecommendationVoiceLanguage()).toBe('en');
    expect(writeRecommendationVoiceLanguage('ta')).toBe('en');
    expect(window.localStorage.getItem(RECOMMENDATION_VOICE_LANG_STORAGE_KEY)).toBe('en');
    expect(readRecommendationVoiceLanguage()).toBe('en');
    expect(writeRecommendationVoiceLanguage('')).toBe('en');
    expect(readRecommendationVoiceLanguage()).toBe('en');
  });

  it('uses TOFU on first native Android /v1/pair and pins the observed certificate', async () => {
    mockIsNativeAndroid.mockReturnValue(true);
    mockNativeRecommendationRequest.mockResolvedValue({
      ok: true,
      status: 200,
      statusText: 'OK',
      body: JSON.stringify({ library: 'demo', voice: true, llm: true }),
      errorKind: 'ok',
      observedFingerprint: fp1,
    });

    const result = await pairRecommendationService(origin);
    expect(result).toEqual({ library: 'demo', voice: true, llm: true });
    expect(mockNativeRecommendationRequest).toHaveBeenCalledWith({
      url: `${origin}/v1/pair`,
      method: 'POST',
      headers: { Origin: window.location.origin },
      body: undefined,
      bodyBase64: undefined,
      contentType: 'application/octet-stream',
      fingerprint: '',
      allowTofu: true,
      timeoutMs: 15000,
    });
    expect(readRecommendationCertFingerprint(origin)).toBe(fp1);
  });

  it('enforces saved pin on subsequent native Android /v1/query requests', async () => {
    mockIsNativeAndroid.mockReturnValue(true);
    writeRecommendationCertFingerprint(origin, fp1);
    mockNativeRecommendationRequest.mockResolvedValue({
      ok: true,
      status: 200,
      statusText: 'OK',
      body: JSON.stringify({ library: 'demo', results: [] }),
      errorKind: 'ok',
      observedFingerprint: fp1,
    });

    const payload = JSON.stringify({ version: 1, mode: 'similar', seed: 't1' });
    await postRecommendation(origin, 'query', { body: payload, timeoutMs: 60000 });
    expect(mockNativeRecommendationRequest).toHaveBeenCalledWith({
      url: `${origin}/v1/query`,
      method: 'POST',
      headers: { Origin: window.location.origin },
      body: payload,
      bodyBase64: undefined,
      contentType: 'application/json',
      fingerprint: fp1,
      allowTofu: false,
      timeoutMs: 60000,
    });
  });

  it('re-pins rotated certificate when allowTofu is explicitly true', async () => {
    mockIsNativeAndroid.mockReturnValue(true);
    writeRecommendationCertFingerprint(origin, fp1);
    mockNativeRecommendationRequest.mockResolvedValue({
      ok: true,
      status: 200,
      statusText: 'OK',
      body: JSON.stringify({ library: 'demo', voice: true, llm: false }),
      errorKind: 'ok',
      observedFingerprint: fp2,
    });

    await pairRecommendationService(origin, undefined, { allowTofu: true });
    expect(mockNativeRecommendationRequest).toHaveBeenCalledWith(
      expect.objectContaining({
        fingerprint: '',
        allowTofu: true,
      }),
    );
    expect(readRecommendationCertFingerprint(origin)).toBe(fp2);
  });

  it('returns actionable error message on native Android cert_mismatch', async () => {
    mockIsNativeAndroid.mockReturnValue(true);
    writeRecommendationCertFingerprint(origin, fp1);
    mockNativeRecommendationRequest.mockResolvedValue({
      ok: false,
      status: 0,
      statusText: '',
      body: '',
      errorKind: 'cert_mismatch',
      observedFingerprint: fp2,
      errorMessage: 'CADENCE_CERT_MISMATCH',
    });

    await expect(postRecommendation(origin, 'query', { body: '{}' })).rejects.toThrow(
      /certificate changed.*Save & Test/i,
    );
  });

  it('base64-encodes ArrayBuffer payloads for /v1/transcribe on native Android', async () => {
    mockIsNativeAndroid.mockReturnValue(true);
    writeRecommendationCertFingerprint(origin, fp1);
    mockNativeRecommendationRequest.mockResolvedValue({
      ok: true,
      status: 200,
      statusText: 'OK',
      body: JSON.stringify({ text: 'play jazz' }),
      errorKind: 'ok',
      observedFingerprint: fp1,
    });

    const pcmBytes = new Uint8Array([0, 1, 2, 255, 128, 64]);
    await postRecommendation(origin, 'transcribe', {
      body: pcmBytes.buffer,
      headers: { 'X-Language': 'en' },
      timeoutMs: 60000,
    });

    expect(mockNativeRecommendationRequest).toHaveBeenCalledWith({
      url: `${origin}/v1/transcribe`,
      method: 'POST',
      headers: { 'X-Language': 'en', Origin: window.location.origin },
      body: undefined,
      bodyBase64: btoa(String.fromCharCode(...pcmBytes)),
      contentType: 'application/octet-stream',
      fingerprint: fp1,
      allowTofu: false,
      timeoutMs: 60000,
    });
  });

  it('preserves explicit Origin header when caller provides one', async () => {
    mockIsNativeAndroid.mockReturnValue(true);
    writeRecommendationCertFingerprint(origin, fp1);
    mockNativeRecommendationRequest.mockResolvedValue({
      ok: true,
      status: 200,
      statusText: 'OK',
      body: JSON.stringify({ library: 'demo', voice: true, llm: true }),
      errorKind: 'ok',
      observedFingerprint: fp1,
    });

    await postRecommendation(origin, 'pair', {
      headers: { origin: 'https://localhost' },
    });

    expect(mockNativeRecommendationRequest).toHaveBeenCalledWith(
      expect.objectContaining({
        headers: { origin: 'https://localhost' },
      }),
    );
  });
});
