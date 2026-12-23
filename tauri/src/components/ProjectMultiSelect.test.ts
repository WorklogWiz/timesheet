import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, within } from '@testing-library/svelte';
import ProjectMultiSelect from './ProjectMultiSelect.svelte';
import type { JiraProjectInfo } from '../lib/types';

const projects: JiraProjectInfo[] = [
  { key: 'ABC', name: 'Alpha Board' },
  { key: 'XYZ', name: 'Xylophone' },
  { key: 'TIME', name: 'Timesheet' },
];

function renderSelect(overrides: Partial<{ selected: string[]; loading: boolean; error: string }> = {}) {
  const onChange = vi.fn();
  render(ProjectMultiSelect, {
    projects,
    selected: [],
    onChange,
    ...overrides,
  });
  return { onChange };
}

describe('ProjectMultiSelect', () => {
  it('shows "All projects" when nothing is selected', () => {
    renderSelect();

    expect(screen.getByText('All projects')).toBeInTheDocument();
    expect(screen.queryByLabelText(/^Remove /)).not.toBeInTheDocument();
  });

  it('renders selected chips and removes a selected project', async () => {
    const { onChange } = renderSelect({ selected: ['ABC', 'TIME'] });

    const chips = screen.getByLabelText('Selected projects');
    expect(within(chips).getByText('ABC')).toBeInTheDocument();
    expect(within(chips).getByText('TIME')).toBeInTheDocument();
    expect(screen.queryByText('All projects')).not.toBeInTheDocument();

    await fireEvent.click(within(chips).getByRole('button', { name: 'Remove ABC' }));

    expect(onChange).toHaveBeenCalledWith(['TIME']);
  });

  it('filters projects by key and name through the search input', async () => {
    renderSelect();

    const search = screen.getByLabelText('Search projects');
    await fireEvent.input(search, { target: { value: 'alpha' } });

    expect(screen.getByRole('button', { name: /ABC/ })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /XYZ/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /TIME/ })).not.toBeInTheDocument();

    await fireEvent.input(search, { target: { value: 'time' } });

    expect(screen.getByRole('button', { name: /TIME/ })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /ABC/ })).not.toBeInTheDocument();
  });

  it('toggles a project on click and removes it when clicked while selected', async () => {
    const { onChange } = renderSelect({ selected: ['XYZ'] });

    const options = screen.getByRole('group', { name: 'Available projects' });
    const abc = within(options).getByRole('button', { name: /ABC/ });
    expect(abc).toHaveAttribute('aria-pressed', 'false');
    await fireEvent.click(abc);
    expect(onChange).toHaveBeenLastCalledWith(['XYZ', 'ABC']);

    const xyz = within(options).getByRole('button', { name: /XYZ/ });
    expect(xyz).toHaveAttribute('aria-pressed', 'true');
    await fireEvent.click(xyz);
    expect(onChange).toHaveBeenLastCalledWith([]);
  });

  it('renders loading and error states', () => {
    const { unmount } = render(ProjectMultiSelect, {
      projects: [],
      selected: [],
      loading: true,
      onChange: vi.fn(),
    });
    expect(screen.getByText('Loading projects…')).toBeInTheDocument();
    unmount();

    render(ProjectMultiSelect, {
      projects: [],
      selected: [],
      error: 'Jira credentials are missing',
      onChange: vi.fn(),
    });
    expect(screen.getByRole('alert')).toHaveTextContent('Jira credentials are missing');
  });
});
