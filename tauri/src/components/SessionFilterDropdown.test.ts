import { beforeEach, describe, expect, it } from 'vitest';
import { get } from 'svelte/store';
import { fireEvent, render, screen } from '@testing-library/svelte';
import SessionFilterDropdown from './SessionFilterDropdown.svelte';
import { hiddenSessionsDrawerOpen, sessionFilter } from '../lib/sessionView';

describe('SessionFilterDropdown', () => {
  beforeEach(() => {
    sessionFilter.set('all');
    hiddenSessionsDrawerOpen.set(false);
  });

  it('opens, selects a filter, and closes', async () => {
    render(SessionFilterDropdown);
    const trigger = screen.getByRole('button', { name: 'Filter sessions: All' });
    expect(trigger).toHaveAttribute('aria-expanded', 'false');

    await fireEvent.click(trigger);
    expect(trigger).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByRole('menu', { name: 'Session filters' })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('menuitemradio', { name: 'Drafts' }));
    expect(get(sessionFilter)).toBe('drafts');
    expect(trigger).toHaveAccessibleName('Filter sessions: Drafts');
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
  });

  it('closes on Escape and outside click', async () => {
    render(SessionFilterDropdown);
    const trigger = screen.getByRole('button', { name: /Filter sessions/ });

    await fireEvent.click(trigger);
    await fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByRole('menu', { name: 'Session filters' })).not.toBeInTheDocument();

    await fireEvent.click(trigger);
    await fireEvent.click(document.body);
    expect(screen.queryByRole('menu', { name: 'Session filters' })).not.toBeInTheDocument();
  });

  it('opens the hidden sessions drawer', async () => {
    render(SessionFilterDropdown);
    await fireEvent.click(screen.getByRole('button', { name: /Filter sessions/ }));
    await fireEvent.click(screen.getByRole('menuitem', { name: 'Hidden sessions' }));

    expect(get(hiddenSessionsDrawerOpen)).toBe(true);
    expect(screen.queryByRole('menu', { name: 'Session filters' })).not.toBeInTheDocument();
  });
});
