import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { PacingSettings } from './PacingSettings';

const config = { initialOverfeedMultiplier: 1, maxOverfeedMultiplier: 1, lockCruiseOnFillOrBackoff: true, retransOnlyBackoff: true, relativeWndDipPct: 92, initialLeadTargetMs: 1200, initialFillLeadMs: 1200 };
const api = vi.hoisted(() => ({ getUpnpPacer: vi.fn(), setUpnpPacer: vi.fn(), getRendererPacing: vi.fn(), saveRendererPacing: vi.fn() }));
vi.mock('../../services/coreRemoteClient', () => ({ createPwaCoreClient: () => api }));

it('loads settings on demand, toggles the pacer and saves the selected recommendation', async () => {
  api.getUpnpPacer.mockResolvedValue(true); api.setUpnpPacer.mockResolvedValue(false);
  api.getRendererPacing.mockResolvedValue({ savedConfig: config, wiredRecommendation: config, wifiRecommendation: { ...config, initialLeadTargetMs: 2000 } });
  api.saveRendererPacing.mockResolvedValue(undefined);
  render(<PacingSettings profile={{ id: 'core', label: 'Core', baseUrl: '', port: 1, token: '' }} output={{ id: 'speaker', label: 'Speaker', transport: 'upnp' }} />);
  expect(api.getUpnpPacer).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole('button', { name: /Renderer pacing/ }));
  await screen.findByLabelText('Initial lead target (ms)');
  fireEvent.click(screen.getByRole('switch', { name: 'UPnP Stream Pacer' }));
  await waitFor(() => expect(screen.getByRole('switch', { name: 'UPnP Stream Pacer' })).toHaveAttribute('aria-checked', 'false'));
  fireEvent.click(screen.getByRole('button', { name: 'Wi-Fi recommended' }));
  expect(api.saveRendererPacing).not.toHaveBeenCalled();
  fireEvent.submit(screen.getByRole('button', { name: 'Save pacing settings' }).closest('form')!);
  await waitFor(() => expect(api.saveRendererPacing).toHaveBeenCalledWith('speaker', { ...config, initialLeadTargetMs: 2000 }));
  expect(await screen.findByText(/Restart the playback engine/)).toBeInTheDocument();
});



