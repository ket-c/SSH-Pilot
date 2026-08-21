import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { api, onTauriEvent } from '@/services/tauri';
import { useLogsStore } from '@/stores/logs';
import { usePublicIpStore } from '@/stores/public-ip';
import type { AppError, ConnectionSnapshot, ConnectionStatus, ServerProfile } from '@/types/connection';

const initialSnapshot: ConnectionSnapshot = {
  status: 'disconnected',
  server: null,
  connectedAt: null,
  publicIp: null,
  serverIp: null,
  latencyMs: null,
  uploadBytes: 0,
  downloadBytes: 0,
  lastError: null,
};

export const useConnectionStore = defineStore('connection', () => {
  const snapshot = ref<ConnectionSnapshot>(initialSnapshot);
  const eventReady = ref(false);
  const operationInFlight = ref(false);

  const isBusy = computed(() =>
    operationInFlight.value ||
    ['preparing', 'authenticating', 'connecting', 'establishing_tunnel', 'applying_routes', 'verifying', 'disconnecting'].includes(
      snapshot.value.status,
    ),
  );
  const isConnected = computed(() => snapshot.value.status === 'connected');

  function setStatus(status: ConnectionStatus) {
    snapshot.value = { ...snapshot.value, status };
  }

  function applySnapshot(next: ConnectionSnapshot) {
    snapshot.value = next;
  }

  function applyError(error: AppError) {
    if (snapshot.value.status === 'connected') return;
    snapshot.value = { ...snapshot.value, status: 'error', lastError: error };
  }

  function clearError() {
    snapshot.value = { ...snapshot.value, lastError: null };
  }

  async function hydrate() {
    try {
      applySnapshot(await api.getConnectionStatus());
    } catch {
      applySnapshot(initialSnapshot);
    }
  }

  async function connect(server: ServerProfile) {
    if (operationInFlight.value || snapshot.value.status === 'connected') return;
    operationInFlight.value = true;
    const logsStore = useLogsStore();
    const publicIpStore = usePublicIpStore();
    setStatus('preparing');
    try {
      const next = await api.connectServer(server.id);
      applySnapshot(next);
      if (next.status === 'connected') {
        void publicIpStore.refresh();
      }
    } catch (error) {
      const normalized = normalizeError(error);
      try {
        const current = await api.getConnectionStatus();
        applySnapshot(current);
        if (current.status !== 'connected') applyError(normalized);
      } catch {
        applyError(normalized);
      }
    } finally {
      operationInFlight.value = false;
      await logsStore.hydrate();
    }
  }

  async function disconnect() {
    if (operationInFlight.value) return;
    operationInFlight.value = true;
    const logsStore = useLogsStore();
    const publicIpStore = usePublicIpStore();
    setStatus('disconnecting');
    try {
      const next = await api.disconnectServer();
      applySnapshot(next);
      if (next.status === 'disconnected') {
        void publicIpStore.refresh();
      }
    } catch (error) {
      applyError(normalizeError(error));
    } finally {
      operationInFlight.value = false;
      await logsStore.hydrate();
    }
  }

  async function registerEvents() {
    if (eventReady.value) return;
    eventReady.value = true;
    await onTauriEvent<ConnectionSnapshot>('tunnel://status', applySnapshot);
    await onTauriEvent<AppError>('tunnel://error', applyError);
  }

  return {
    snapshot,
    isBusy,
    isConnected,
    hydrate,
    connect,
    disconnect,
    clearError,
    registerEvents,
  };
});

function normalizeError(error: unknown): AppError {
  if (typeof error === 'object' && error) {
    if ('message' in error) return error as AppError;
    if ('details' in error || 'code' in error) {
      const candidate = error as Partial<AppError>;
      return {
        code: candidate.code ?? 'UNKNOWN_ERROR',
        message: candidate.message ?? 'The operation failed.',
        details: candidate.details ?? null,
      };
    }
  }
  return {
    code: 'UNKNOWN_ERROR',
    message: 'The operation failed.',
    details: String(error),
  };
}
