import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { DiagnosticsSheet } from './DiagnosticsSheet';
import { setMobileSupportWebhookUrl } from '../../services/mobileDiagnostics';

vi.mock('../../platform/cadenceBridge', () => ({
  isNativeAndroid: () => false,
  CadenceRemote: {
    requestNotificationPermission: vi.fn().mockResolvedValue({ granted: true }),
    openBatterySettings: vi.fn().mockResolvedValue(undefined),
  },
}));

describe('DiagnosticsSheet offline support export', () => {
  beforeEach(() => {
    setMobileSupportWebhookUrl('https://script.google.com/macros/s/mobile-test/exec');
  });

  it('enables 1-click webhook submit and offline report export only after explicit consent', async () => {
    const user = userEvent.setup();
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(
        JSON.stringify({
          ok: true,
          ticketId: 'CAD-MOB-42',
          message: 'Saved to Drive & sent email.',
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } }
      )
    );

    render(
      <DiagnosticsSheet
        isOpen
        onClose={vi.fn()}
        activeProfile={null}
        isConnected={false}
        isConnecting={false}
        connectionDiagnostic={null}
        lockScreenControls={false}
        onToggleLockScreenControls={vi.fn()}
        onRunDiagnostics={vi.fn().mockResolvedValue({
          network: {
            isWifi: true,
            isCellular: false,
            isVpn: false,
            localIpv4s: ['192.168.1.25'],
            isBatteryOptimized: false,
          },
          probe: null,
          diagnostic: null,
        })}
        onProbeAlternateEndpoints={vi.fn().mockResolvedValue(false)}
        onRetryConnection={vi.fn()}
        onUpdatePin={vi.fn()}
        onTrustFingerprint={vi.fn()}
        onSwitchDesktop={vi.fn()}
        onDisconnectDesktop={vi.fn()}
      />
    );

    const sendBtn = screen.getByRole('button', { name: /Send to Support/i });
    const exportBtn = screen.getByRole('button', { name: /Export Report/i });
    expect(sendBtn).toBeDisabled();
    expect(exportBtn).toBeDisabled();

    await user.click(
      screen.getByRole('checkbox', { name: /Consent to share mobile diagnostic report/i })
    );
    expect(sendBtn).toBeEnabled();
    expect(exportBtn).toBeEnabled();

    await user.click(sendBtn);
    await waitFor(() => {
      expect(fetchSpy).toHaveBeenCalledWith(
        'https://script.google.com/macros/s/mobile-test/exec',
        expect.objectContaining({ method: 'POST' })
      );
    });
    expect(screen.getByRole('status')).toHaveTextContent(/CAD-MOB-42/i);

    await user.click(exportBtn);
    expect(screen.getByRole('status')).toHaveTextContent(/matbhuvitech@gmail\.com/i);

    fetchSpy.mockRestore();
  });

  it('allows typing a custom mobile problem description and includes it in the submitted report', async () => {
    const user = userEvent.setup();
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(
        JSON.stringify({
          ok: true,
          ticketId: 'CAD-MOB-CUSTOM-1',
          message: 'Saved custom report.',
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } }
      )
    );

    render(
      <DiagnosticsSheet
        isOpen
        onClose={vi.fn()}
        activeProfile={null}
        isConnected={false}
        isConnecting={false}
        connectionDiagnostic={null}
        lockScreenControls={false}
        onToggleLockScreenControls={vi.fn()}
        onRunDiagnostics={vi.fn().mockResolvedValue({
          network: {
            isWifi: true,
            isCellular: false,
            isVpn: false,
            localIpv4s: ['192.168.1.25'],
            isBatteryOptimized: false,
          },
          probe: null,
          diagnostic: null,
        })}
        onProbeAlternateEndpoints={vi.fn().mockResolvedValue(false)}
        onRetryConnection={vi.fn()}
        onUpdatePin={vi.fn()}
        onTrustFingerprint={vi.fn()}
        onSwitchDesktop={vi.fn()}
        onDisconnectDesktop={vi.fn()}
      />
    );

    await user.type(
      screen.getByLabelText(/Describe mobile issue/i),
      'Lock-screen play button disappears on Pixel 9'
    );
    await user.click(
      screen.getByRole('checkbox', { name: /Consent to share mobile diagnostic report/i })
    );
    await user.click(screen.getByRole('button', { name: /Send to Support/i }));

    await waitFor(() => {
      expect(fetchSpy).toHaveBeenCalledTimes(1);
    });
    const bodyText = String(fetchSpy.mock.calls[0]?.[1]?.body ?? '');
    const parsed = JSON.parse(bodyText) as { scenarioLabel: string; jsonPayload: string };
    expect(parsed.scenarioLabel).toBe('Lock-screen play button disappears on Pixel 9');
    expect(parsed.jsonPayload).toContain('Lock-screen play button disappears on Pixel 9');

    fetchSpy.mockRestore();
  });

  it('shows Local HTTP for http:// profiles even with a stale certFingerprint and Pinned TLS only for https://', () => {
    const baseProps = {
      isOpen: true,
      onClose: vi.fn(),
      isConnected: true,
      isConnecting: false,
      connectionDiagnostic: null,
      lockScreenControls: false,
      onToggleLockScreenControls: vi.fn(),
      onRunDiagnostics: vi.fn().mockResolvedValue({
        network: { isWifi: true, isCellular: false, isVpn: false, localIpv4s: ['192.168.1.25'], isBatteryOptimized: false, notificationsEnabled: true },
        probe: null,
        diagnostic: null,
      }),
      onProbeAlternateEndpoints: vi.fn().mockResolvedValue(false),
      onRetryConnection: vi.fn(),
      onUpdatePin: vi.fn(),
      onTrustFingerprint: vi.fn(),
      onSwitchDesktop: vi.fn(),
      onDisconnectDesktop: vi.fn(),
    };

    const { rerender } = render(
      <DiagnosticsSheet
        {...baseProps}
        activeProfile={{
          id: 'http-core',
          label: 'Local Core',
          baseUrl: 'http://192.168.1.50:9100',
          port: 9100,
          token: 'tok',
          certFingerprint: 'abcdef123456',
          engineKind: 'core',
        }}
      />
    );

    expect(screen.getByText('Local HTTP')).toBeInTheDocument();
    expect(screen.queryByText('Pinned TLS')).not.toBeInTheDocument();

    rerender(
      <DiagnosticsSheet
        {...baseProps}
        activeProfile={{
          id: 'https-desktop',
          label: 'Studio Desktop',
          baseUrl: 'https://192.168.1.20:4040',
          port: 4040,
          token: '1234',
          certFingerprint: 'abcdef123456',
          engineKind: 'local',
        }}
      />
    );

    expect(screen.getByText('Pinned TLS')).toBeInTheDocument();
    expect(screen.queryByText('Local HTTP')).not.toBeInTheDocument();
  });

  it('lets users scan and select a UPnP output device directly from Connection & Engine Status', async () => {
    const user = userEvent.setup();
    const onChangeOutputDevice = vi.fn();
    const onRefreshOutputDevices = vi.fn();

    render(
      <DiagnosticsSheet
        isOpen
        onClose={vi.fn()}
        activeProfile={{
          id: 'core-1',
          label: 'Ubuntu Playback Engine',
          baseUrl: 'https://192.168.1.50:4040',
          port: 4040,
          token: 'tok',
          engineKind: 'core',
        }}
        isConnected
        isConnecting={false}
        connectionDiagnostic={null}
        lockScreenControls={false}
        onToggleLockScreenControls={vi.fn()}
        onRunDiagnostics={vi.fn().mockResolvedValue({
          network: {
            isWifi: true,
            isCellular: false,
            isVpn: false,
            localIpv4s: ['192.168.1.25'],
            isBatteryOptimized: false,
          },
          probe: null,
          diagnostic: null,
        })}
        onProbeAlternateEndpoints={vi.fn().mockResolvedValue(false)}
        onRetryConnection={vi.fn()}
        onUpdatePin={vi.fn()}
        onTrustFingerprint={vi.fn()}
        onSwitchDesktop={vi.fn()}
        onDisconnectDesktop={vi.fn()}
        activeUpnpRendererId={null}
        activeOutputLabel="No UPnP Renderer Selected"
        outputDevices={['No UPnP Renderer Selected', 'ROSE-67', '34" Odyssey OLED G8']}
        canRefreshOutputs
        onChangeOutputDevice={onChangeOutputDevice}
        onRefreshOutputDevices={onRefreshOutputDevices}
        onGetRendererPacing={vi.fn()}
        onSaveRendererPacing={vi.fn()}
      />
    );

    expect(screen.queryByText('UPnP Stream Pacing')).not.toBeInTheDocument();

    const select = screen.getByLabelText('Engine output device');
    await user.selectOptions(select, 'ROSE-67');
    expect(onChangeOutputDevice).toHaveBeenCalledWith('ROSE-67');

    await user.click(screen.getByRole('button', { name: 'Scan output devices' }));
    expect(onRefreshOutputDevices).toHaveBeenCalledTimes(1);
  });

  it('saves Recommendation Engine IP address in Settings and tests connection without a token', async () => {
    window.localStorage.clear();
    const user = userEvent.setup();
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ library: 'lib-tamil', voice: true }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      })
    );

    render(
      <DiagnosticsSheet
        isOpen
        onClose={vi.fn()}
        activeProfile={null}
        isConnected={false}
        isConnecting={false}
        connectionDiagnostic={null}
        lockScreenControls={false}
        onToggleLockScreenControls={vi.fn()}
        onRunDiagnostics={vi.fn().mockResolvedValue({
          network: {
            isWifi: true,
            isCellular: false,
            isVpn: false,
            localIpv4s: ['192.168.1.25'],
            isBatteryOptimized: false,
          },
          probe: null,
          diagnostic: null,
        })}
        onProbeAlternateEndpoints={vi.fn().mockResolvedValue(false)}
        onRetryConnection={vi.fn()}
        onUpdatePin={vi.fn()}
        onTrustFingerprint={vi.fn()}
        onSwitchDesktop={vi.fn()}
        onDisconnectDesktop={vi.fn()}
      />
    );

    const ipInput = screen.getByRole('textbox', { name: /Recommendation Engine IP address/i });
    await user.type(ipInput, '192.168.1.50');
    await user.click(screen.getByRole('button', { name: /Save & Test/i }));

    expect(window.localStorage.getItem('cadence.recommendation.host.v1')).toBe('https://192.168.1.50:8443');
    expect(fetchSpy).toHaveBeenCalledWith(
      'https://192.168.1.50:8443/v1/pair',
      expect.objectContaining({ method: 'POST' })
    );
    const headers = (fetchSpy.mock.calls[0]?.[1]?.headers ?? {}) as Record<string, string>;
    expect(headers.Authorization).toBeUndefined();
    expect(await screen.findByText(/Connected · Library: lib-tamil/i)).toBeInTheDocument();

    fetchSpy.mockRestore();
  });

  it('keeps Recommendation Engine Save & Test status across parent re-renders with a new onClose reference', async () => {
    window.localStorage.clear();
    const user = userEvent.setup();
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ library: 'lib-tamil', voice: true }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      })
    );
    const onRunDiagnostics = vi.fn().mockResolvedValue({
      network: {
        isWifi: true,
        isCellular: false,
        isVpn: false,
        localIpv4s: ['192.168.1.147'],
        isBatteryOptimized: false,
      },
      probe: null,
      diagnostic: null,
    });
    const baseProps = {
      isOpen: true,
      activeProfile: null,
      isConnected: false,
      isConnecting: false,
      connectionDiagnostic: null,
      lockScreenControls: false,
      onToggleLockScreenControls: vi.fn(),
      onRunDiagnostics,
      onProbeAlternateEndpoints: vi.fn().mockResolvedValue(false),
      onRetryConnection: vi.fn(),
      onUpdatePin: vi.fn(),
      onTrustFingerprint: vi.fn(),
      onSwitchDesktop: vi.fn(),
      onDisconnectDesktop: vi.fn(),
    };

    const { rerender } = render(<DiagnosticsSheet {...baseProps} onClose={() => {}} />);

    await user.type(
      screen.getByRole('textbox', { name: /Recommendation Engine IP address/i }),
      '192.168.1.120'
    );
    await user.click(screen.getByRole('button', { name: /Save & Test/i }));
    expect(await screen.findByText(/Connected · Library: lib-tamil/i)).toBeInTheDocument();

    rerender(<DiagnosticsSheet {...baseProps} onClose={() => {}} />);
    expect(screen.getByText(/Connected · Library: lib-tamil/i)).toBeInTheDocument();

    fetchSpy.mockRestore();
  });
});
