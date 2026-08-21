import { defineStore } from 'pinia';
import { ref } from 'vue';
import { api, desktopAvailable, onTauriEvent } from '@/services/tauri';
import type { LogEntry } from '@/types/connection';

export const useLogsStore = defineStore('logs', () => {
  const entries = ref<LogEntry[]>([]);
  const eventReady = ref(false);

  async function hydrate() {
    if (!desktopAvailable) return;
    try {
      entries.value = await api.getLogs();
    } catch {
      entries.value = [];
    }
  }

  async function clear() {
    await api.clearLogs();
    entries.value = [];
  }

  async function exportAll() {
    return api.exportLogs();
  }

  async function registerEvents() {
    if (eventReady.value) return;
    eventReady.value = true;
    await onTauriEvent<LogEntry>('logs://entry', (entry) => {
      entries.value = [entry, ...entries.value].slice(0, 500);
    });
  }

  return { entries, hydrate, clear, exportAll, registerEvents };
});
