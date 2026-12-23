import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/svelte';
import IssueInput from './IssueInput.svelte';
import { api } from '../lib/api';

vi.mock('../lib/api', () => ({
  api: { getAllJiraIssues: vi.fn() },
}));

describe('IssueInput', () => {
  beforeEach(() => {
    vi.mocked(api.getAllJiraIssues).mockResolvedValue([
      { key: 'ABC-2', summary: 'Second issue', from_cache: true },
      { key: 'ABC-1', summary: 'First issue', from_cache: false },
      { key: 'XYZ-9', summary: 'Other project', from_cache: true },
    ]);
  });

  it('shows suggestions when focused and selects one', async () => {
    render(IssueInput, { id: 'issue', value: '' });
    const input = screen.getByRole('combobox') as HTMLInputElement;

    await fireEvent.focus(input);
    const options = await screen.findAllByRole('option');
    expect(options.map((o) => o.textContent)).toEqual([
      expect.stringContaining('ABC-1'),
      expect.stringContaining('ABC-2'),
      expect.stringContaining('XYZ-9'),
    ]);

    await fireEvent.click(screen.getByRole('option', { name: /ABC-2/ }));
    expect(input.value).toBe('ABC-2');
    expect(screen.queryByRole('listbox')).not.toBeInTheDocument();
  });

  it('filters by key or summary while typing and supports keyboard selection', async () => {
    render(IssueInput, { id: 'issue', value: '' });
    const input = screen.getByRole('combobox');

    await fireEvent.focus(input);
    await screen.findAllByRole('option');
    await fireEvent.input(input, { target: { value: 'other' } });
    expect(screen.getByRole('option', { name: /XYZ-9/ })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: /ABC-1/ })).not.toBeInTheDocument();

    await fireEvent.keyDown(input, { key: 'ArrowDown' });
    await fireEvent.keyDown(input, { key: 'Enter' });
    expect((input as HTMLInputElement).value).toBe('XYZ-9');
  });

  it('uses the project filter when focused and accepts typed keys outside it on search', async () => {
    render(IssueInput, { id: 'issue', value: '', projectFilter: 'ABC' });
    const input = screen.getByRole('combobox');

    await fireEvent.focus(input);
    expect(await screen.findByRole('option', { name: /ABC-1/ })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: /XYZ-9/ })).not.toBeInTheDocument();

    await fireEvent.input(input, { target: { value: 'xyz' } });
    expect(await screen.findByRole('option', { name: /XYZ-9/ })).toBeInTheDocument();
  });

  it('closes the suggestion list on Escape without leaking to a parent modal', async () => {
    render(IssueInput, { id: 'issue', value: '' });
    const input = screen.getByRole('combobox');
    await fireEvent.focus(input);
    await screen.findAllByRole('option');

    await fireEvent.keyDown(input, { key: 'Escape' });
    expect(screen.queryByRole('listbox')).not.toBeInTheDocument();
  });

  it('supports arrow-up, hover selection, Tab dismissal, and outside clicks', async () => {
    render(IssueInput, { id: 'issue', value: '' });
    const input = screen.getByRole('combobox');

    await fireEvent.keyDown(input, { key: 'ArrowDown' });
    const options = await screen.findAllByRole('option');
    expect(screen.getByRole('listbox')).toBeInTheDocument();

    await fireEvent.keyDown(input, { key: 'ArrowDown' });
    expect(options[0]).toHaveAttribute('aria-selected', 'true');
    await fireEvent.keyDown(input, { key: 'ArrowUp' });
    expect(options[options.length - 1]).toHaveAttribute('aria-selected', 'true');

    await fireEvent.mouseEnter(options[0]);
    expect(options[0]).toHaveAttribute('aria-selected', 'true');
    await fireEvent.mouseDown(options[0]);
    expect(options[0]).toHaveClass('active');

    await fireEvent.keyDown(input, { key: 'Tab' });
    expect(screen.queryByRole('listbox')).not.toBeInTheDocument();

    await fireEvent.focus(input);
    await screen.findAllByRole('option');
    await fireEvent.mouseDown(document.body);
    expect(screen.queryByRole('listbox')).not.toBeInTheDocument();
  });

  it('shows load errors and recovers on the next input', async () => {
    vi.mocked(api.getAllJiraIssues)
      .mockRejectedValueOnce(new Error('issues down'))
      .mockResolvedValueOnce([{ key: 'ABC-1', summary: 'First issue', from_cache: false }]);
    render(IssueInput, { id: 'issue', value: '' });
    const input = screen.getByRole('combobox');

    await fireEvent.focus(input);
    expect(await screen.findByRole('alert')).toHaveTextContent('issues down');

    await fireEvent.input(input, { target: { value: 'abc' } });
    expect(await screen.findByRole('option', { name: /ABC-1/ })).toBeInTheDocument();
  });

  it('does not open suggestions when disabled', async () => {
    render(IssueInput, { id: 'issue', value: '', disabled: true });
    const input = screen.getByRole('combobox');
    await fireEvent.focus(input);
    await fireEvent.keyDown(input, { key: 'ArrowDown' });
    expect(screen.queryByRole('listbox')).not.toBeInTheDocument();
  });
});
