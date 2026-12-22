import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { act, fireEvent, render, screen } from '@testing-library/svelte';
import ToastStack from './ToastStack.svelte';
import { dismissToast, pushToast, toasts } from '../lib/toasts';

function clearToasts() {
  for (const toast of get(toasts)) {
    dismissToast(toast.id);
  }
}

describe('ToastStack', () => {
  beforeEach(() => {
    clearToasts();
    vi.useRealTimers();
  });

  afterEach(() => {
    clearToasts();
    vi.useRealTimers();
  });

  it('renders pushed toast messages in a status region', async () => {
    render(ToastStack);

    await act(() => {
      pushToast('Session saved', 'success');
    });

    const status = screen.getByRole('status');
    expect(status).toHaveTextContent('Session saved');
  });

  it('removes a toast when its dismiss button is clicked', async () => {
    render(ToastStack);

    await act(() => {
      pushToast('Draft deleted');
    });

    expect(screen.getByText('Draft deleted')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: /dismiss/i }));
    expect(screen.queryByText('Draft deleted')).not.toBeInTheDocument();
  });

  it('auto-dismisses toasts after about four seconds', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    render(ToastStack);

    await act(() => {
      pushToast('Auto dismiss');
    });
    expect(screen.getByText('Auto dismiss')).toBeInTheDocument();

    await act(async () => {
      vi.advanceTimersByTime(4100);
    });

    expect(screen.queryByText('Auto dismiss')).not.toBeInTheDocument();
  });

  it('does not stack duplicate messages', async () => {
    render(ToastStack);

    await act(() => {
      pushToast('Same message');
      pushToast('Same message');
    });

    expect(screen.getAllByText('Same message')).toHaveLength(1);
  });
});
