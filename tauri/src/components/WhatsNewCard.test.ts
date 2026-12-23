import { describe, expect, it } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/svelte';
import WhatsNewCard, {
  WHATS_NEW_STORAGE_KEY,
  WHATS_NEW_VERSION,
} from './WhatsNewCard.svelte';

describe('WhatsNewCard', () => {
  it('explains the local draft/Jira model and dismisses with a version key', async () => {
    render(WhatsNewCard);

    expect(
      screen.getByRole('heading', { name: "What's new: local drafts and Jira" })
    ).toBeInTheDocument();
    expect(screen.getByText(/Sessions without an issue stay local as drafts/)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Got it' }));

    expect(screen.queryByRole('heading', { name: "What's new: local drafts and Jira" })).not.toBeInTheDocument();
    expect(localStorage.getItem(WHATS_NEW_STORAGE_KEY)).toBe(WHATS_NEW_VERSION);
  });

  it('stays hidden when the current version was already dismissed', () => {
    localStorage.setItem(WHATS_NEW_STORAGE_KEY, WHATS_NEW_VERSION);
    render(WhatsNewCard);

    expect(screen.queryByRole('heading', { name: "What's new: local drafts and Jira" })).not.toBeInTheDocument();
  });

  it('shows again when a newer version key is stored', () => {
    localStorage.setItem(WHATS_NEW_STORAGE_KEY, 'older-version');
    render(WhatsNewCard);

    expect(
      screen.getByRole('heading', { name: "What's new: local drafts and Jira" })
    ).toBeInTheDocument();
  });
});
