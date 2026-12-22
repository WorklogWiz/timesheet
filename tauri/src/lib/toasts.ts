import { get, writable } from 'svelte/store';

export type ToastKind = 'info' | 'success' | 'error';

export interface Toast {
  id: number;
  message: string;
  kind: ToastKind;
}

export const TOAST_AUTO_DISMISS_MS = 4000;

export const toasts = writable<Toast[]>([]);

let nextToastId = 1;
const dismissTimers = new Map<number, ReturnType<typeof setTimeout>>();

export function dismissToast(id: number): void {
  const timer = dismissTimers.get(id);
  if (timer !== undefined) {
    clearTimeout(timer);
    dismissTimers.delete(id);
  }
  toasts.update((current) => current.filter((toast) => toast.id !== id));
}

export function pushToast(message: string, kind: ToastKind = 'info'): number {
  const existing = get(toasts).find((toast) => toast.message === message && toast.kind === kind);
  if (existing) {
    return existing.id;
  }

  const id = nextToastId++;
  toasts.update((current) => [...current, { id, message, kind }]);

  const timer = setTimeout(() => {
    dismissToast(id);
  }, TOAST_AUTO_DISMISS_MS);
  dismissTimers.set(id, timer);

  return id;
}
