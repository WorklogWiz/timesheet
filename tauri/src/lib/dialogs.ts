import { writable } from 'svelte/store';

// Shared dialog visibility stores. Task 7 wires the global SyncDialog to this.
export const syncDialogOpen = writable(false);
