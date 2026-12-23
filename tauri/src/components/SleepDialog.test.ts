import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import SleepDialog from './SleepDialog.svelte';
import { api } from '../lib/api';
import { clearSleepPrompt, sleepPrompt } from '../lib/stores';

vi.mock('../lib/api', () => ({
  api: {
    sleepAction: vi.fn(),
  },
}));

describe('SleepDialog', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    clearSleepPrompt();
    vi.mocked(api.sleepAction).mockResolvedValue(undefined);
  });

  it('shows the sleep prompt without an issue and sends the chosen action', async () => {
    vi.mocked(api.sleepAction).mockImplementation(async () => {
      clearSleepPrompt();
    });
    sleepPrompt.set({ sleepDuration: '15m', issueKey: null });
    render(SleepDialog);

    const dialog = await screen.findByRole('dialog', { name: 'System wake detected' });
    expect(dialog).toHaveTextContent('15m');
    expect(dialog).toHaveTextContent('You have an active timer running.');

    await fireEvent.click(screen.getByRole('button', { name: 'Keep working' }));
    await waitFor(() => expect(api.sleepAction).toHaveBeenCalledWith('continue'));
    expect(get(sleepPrompt)).toBeNull();
  });

  it('shows the issue key and reports action failures', async () => {
    vi.mocked(api.sleepAction).mockRejectedValueOnce(new Error('backend busy'));
    sleepPrompt.set({ sleepDuration: '1h 5m', issueKey: 'ABC-1' });
    render(SleepDialog);

    const dialog = await screen.findByRole('dialog', { name: 'System wake detected' });
    expect(dialog).toHaveTextContent('ABC-1');
    await fireEvent.click(screen.getByRole('button', { name: 'Stop at sleep' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('backend busy');
    expect(get(sleepPrompt)).not.toBeNull();
  });

  it('dismisses without clearing the pending prompt', async () => {
    sleepPrompt.set({ sleepDuration: '15m', issueKey: 'ABC-1' });
    render(SleepDialog);
    await screen.findByRole('dialog', { name: 'System wake detected' });

    await fireEvent.click(screen.getByRole('button', { name: 'Close dialog' }));
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'System wake detected' })).not.toBeInTheDocument()
    );
    expect(get(sleepPrompt)).toEqual({ sleepDuration: '15m', issueKey: 'ABC-1' });
  });
});
