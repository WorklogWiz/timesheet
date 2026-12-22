import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/svelte';
import AppSidebar from './AppSidebar.svelte';
import type { Route } from '../lib/types';

function renderSidebar(
  overrides: Partial<{
    currentRoute: Route;
    collapsed: boolean;
    onToggleCollapsed: () => void;
  }> = {}
) {
  return render(AppSidebar, {
    currentRoute: '/sessions',
    collapsed: false,
    onToggleCollapsed: vi.fn(),
    ...overrides,
  });
}

describe('AppSidebar', () => {
  it('renders Sessions, Week, and Settings links with correct hrefs and labels', () => {
    renderSidebar();

    const sessions = screen.getByRole('link', { name: 'Sessions' });
    const week = screen.getByRole('link', { name: 'Week' });
    const settings = screen.getByRole('link', { name: 'Settings' });

    expect(sessions).toHaveAttribute('href', '#/sessions');
    expect(week).toHaveAttribute('href', '#/week');
    expect(settings).toHaveAttribute('href', '#/settings');

    expect(screen.queryByRole('link', { name: 'Timer' })).not.toBeInTheDocument();
    expect(screen.getByText('Sessions')).toBeInTheDocument();
    expect(screen.getByText('Week')).toBeInTheDocument();
    expect(screen.getByText('Settings')).toBeInTheDocument();
  });

  it('marks the active route with aria-current="page" and only that route', () => {
    renderSidebar({ currentRoute: '/week' });

    expect(screen.getByRole('link', { name: 'Week' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('link', { name: 'Sessions' })).not.toHaveAttribute('aria-current');
    expect(screen.getByRole('link', { name: 'Settings' })).not.toHaveAttribute('aria-current');
  });

  it('hides text labels in collapsed mode while keeping links accessible', () => {
    renderSidebar({ collapsed: true });

    expect(screen.queryByText('Sessions')).not.toBeInTheDocument();
    expect(screen.queryByText('Week')).not.toBeInTheDocument();
    expect(screen.queryByText('Settings')).not.toBeInTheDocument();

    expect(screen.getByRole('link', { name: 'Sessions' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Week' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Settings' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /sidebar/i })).not.toBeInTheDocument();
  });

  it('renders the collapse button inside the expanded sidebar and calls onToggleCollapsed', async () => {
    const onToggleCollapsed = vi.fn();
    renderSidebar({ onToggleCollapsed });

    const collapse = screen.getByRole('button', { name: 'Collapse sidebar' });
    expect(collapse).toHaveAttribute('aria-expanded', 'true');
    expect(collapse).toHaveAttribute('aria-controls', 'app-sidebar');
    expect(screen.queryByText('Timesheet')).not.toBeInTheDocument();
    await fireEvent.click(collapse);
    expect(onToggleCollapsed).toHaveBeenCalledTimes(1);
  });
});
