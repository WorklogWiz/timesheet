import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/svelte';
import { createRawSnippet } from 'svelte';
import Modal from './Modal.svelte';
import ConfirmDialog from './ConfirmDialog.svelte';

function makeChildren(
  html = '<div><p>Modal body</p><button type="button">Action A</button><button type="button">Action B</button></div>'
) {
  return createRawSnippet(() => ({ render: () => html }));
}

describe('Modal', () => {
  afterEach(() => {
    document.getElementById('modal-test-trigger')?.remove();
  });

  it('renders title and children when shown and hides when false', async () => {
    const onClose = vi.fn();
    const { rerender } = render(Modal, {
      show: true,
      title: 'Edit session',
      description: 'Update the details',
      onClose,
      children: makeChildren(),
    });

    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(screen.getByText('Edit session')).toBeInTheDocument();
    expect(screen.getByText('Update the details')).toBeInTheDocument();
    expect(screen.getByText('Modal body')).toBeInTheDocument();

    const labelledBy = dialog.getAttribute('aria-labelledby');
    expect(labelledBy).toBeTruthy();
    expect(document.getElementById(labelledBy!)).toHaveTextContent('Edit session');

    await rerender({ show: false });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('calls onClose on Escape', async () => {
    const onClose = vi.fn();
    render(Modal, {
      show: true,
      title: 'Confirm',
      onClose,
      children: makeChildren(),
    });

    await fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });

    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('calls onClose when the close button is clicked', async () => {
    const onClose = vi.fn();
    render(Modal, {
      show: true,
      title: 'Closable',
      onClose,
      children: makeChildren(),
    });

    await fireEvent.click(screen.getByRole('button', { name: /close/i }));

    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('traps Tab focus inside the dialog', async () => {
    render(Modal, {
      show: true,
      title: 'Focus',
      onClose: vi.fn(),
      children: makeChildren(),
    });

    const dialog = screen.getByRole('dialog');
    expect(dialog.contains(document.activeElement)).toBe(true);

    const buttons = screen.getAllByRole('button');
    const first = buttons[0];
    const last = buttons[buttons.length - 1];
    expect(buttons.length).toBeGreaterThanOrEqual(2);

    await fireEvent.keyDown(dialog, { key: 'Tab' });
    expect(first).toHaveFocus();

    last.focus();
    await fireEvent.keyDown(last, { key: 'Tab' });
    expect(first).toHaveFocus();

    first.focus();
    await fireEvent.keyDown(first, { key: 'Tab', shiftKey: true });
    expect(last).toHaveFocus();
  });

  it('restores focus to the previously focused element when closed', async () => {
    const trigger = document.createElement('button');
    trigger.id = 'modal-test-trigger';
    trigger.textContent = 'Open modal';
    document.body.appendChild(trigger);
    trigger.focus();
    expect(trigger).toHaveFocus();

    const { rerender } = render(Modal, {
      show: true,
      title: 'Restore',
      onClose: vi.fn(),
      children: makeChildren(),
    });

    expect(screen.getByRole('dialog').contains(document.activeElement)).toBe(true);

    await rerender({ show: false });
    expect(trigger).toHaveFocus();
  });

  it('blocks closing when closeDisabled is true', async () => {
    const onClose = vi.fn();
    const { rerender } = render(Modal, {
      show: true,
      title: 'Busy',
      closeDisabled: true,
      onClose,
      children: makeChildren(),
    });

    const closeButton = screen.getByRole('button', { name: /close/i });
    expect(closeButton).toBeDisabled();
    await fireEvent.click(closeButton);
    await fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    expect(onClose).not.toHaveBeenCalled();

    await rerender({ closeDisabled: false });
    await fireEvent.click(screen.getByRole('button', { name: /close/i }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('closes on overlay click only when closeOnOverlay is true', async () => {
    const onClose = vi.fn();
    const { container, rerender } = render(Modal, {
      show: true,
      title: 'Overlay',
      closeOnOverlay: false,
      onClose,
      children: makeChildren(),
    });

    const overlay = container.querySelector('.modal-overlay') as HTMLElement;
    expect(overlay).not.toBeNull();

    await fireEvent.click(overlay);
    expect(onClose).not.toHaveBeenCalled();

    await rerender({ closeOnOverlay: true });
    await fireEvent.click(screen.getByRole('dialog'));
    expect(onClose).not.toHaveBeenCalled();

    await fireEvent.click(overlay);
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe('ConfirmDialog', () => {
  it('renders title and message and wires confirm/cancel actions', async () => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();
    render(ConfirmDialog, {
      show: true,
      title: 'Discard timer?',
      message: 'This removes the active timer.',
      confirmLabel: 'Discard',
      cancelLabel: 'Keep',
      destructive: true,
      onConfirm,
      onCancel,
    });

    expect(screen.getByRole('dialog')).toHaveTextContent('Discard timer?');
    expect(screen.getByText('This removes the active timer.')).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Discard' }));
    expect(onConfirm).toHaveBeenCalledTimes(1);

    await fireEvent.click(screen.getByRole('button', { name: 'Keep' }));
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it('disables confirm while busy and shows errors', async () => {
    render(ConfirmDialog, {
      show: true,
      title: 'Delete worklog',
      message: 'Cannot be undone.',
      confirmLabel: 'Delete',
      busy: true,
      error: 'Jira request failed',
      onConfirm: vi.fn(),
      onCancel: vi.fn(),
    });

    expect(screen.getByRole('button', { name: 'Delete' })).toBeDisabled();
    expect(screen.getByRole('alert')).toHaveTextContent('Jira request failed');
  });

  it('blocks Escape, close button, and cancel while busy', async () => {
    const onCancel = vi.fn();
    const { rerender } = render(ConfirmDialog, {
      show: true,
      title: 'Delete worklog',
      message: 'Cannot be undone.',
      confirmLabel: 'Delete',
      busy: true,
      onConfirm: vi.fn(),
      onCancel,
    });

    expect(screen.getByRole('button', { name: 'Cancel' })).toBeDisabled();
    await fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    await fireEvent.click(screen.getByRole('button', { name: /close/i }));
    expect(onCancel).not.toHaveBeenCalled();

    await rerender({ busy: false });
    expect(screen.getByRole('button', { name: 'Cancel' })).toBeEnabled();
    await fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    expect(onCancel).toHaveBeenCalledTimes(1);
  });
});
