import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/svelte';
import FirstRunCard from './FirstRunCard.svelte';

describe('FirstRunCard', () => {
  it('explains local drafts and forwards both actions', async () => {
    const onConnect = vi.fn();
    const onUseLocally = vi.fn();
    render(FirstRunCard, { onConnect, onUseLocally });

    expect(screen.getByRole('heading', { name: 'Welcome to Timesheet' })).toBeInTheDocument();
    expect(screen.getByText(/stay as local drafts on this computer/)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Connect Jira' }));
    expect(onConnect).toHaveBeenCalledTimes(1);

    await fireEvent.click(screen.getByRole('button', { name: 'Use locally without Jira' }));
    expect(onUseLocally).toHaveBeenCalledTimes(1);
  });
});
