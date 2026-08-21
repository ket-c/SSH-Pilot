import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  ConnectionSnapshot,
  DiagnosticResult,
  LogEntry,
  RoutingProfile,
  ServerProfile,
} from '@/types/connection';

export function tauriInvoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) {
    return Promise.reject({
      code: 'DESKTOP_BACKEND_UNAVAILABLE',
      message: 'Desktop backend unavailable.',
      details: 'This action is available in the SSHPilot desktop app.',
    });
  }
  return invoke<T>(command, args);
}

export const desktopAvailable = isTauri();

export const api = {
  connectServer: (serverId: string) => tauriInvoke<ConnectionSnapshot>('connect_server', { serverId }),
  disconnectServer: () => tauriInvoke<ConnectionSnapshot>('disconnect_server'),
  testSshConnection: (serverId: string) => tauriInvoke<DiagnosticResult>('test_ssh_connection', { serverId }),
  getConnectionStatus: () => tauriInvoke<ConnectionSnapshot>('get_connection_status'),
  listServerProfiles: () => tauriInvoke<ServerProfile[]>('list_server_profiles'),
  createServerProfile: (profile: ServerProfile) => tauriInvoke<ServerProfile>('create_server_profile', { profile }),
  updateServerProfile: (profile: ServerProfile) => tauriInvoke<ServerProfile>('update_server_profile', { profile }),
  deleteServerProfile: (serverId: string) => tauriInvoke<void>('delete_server_profile', { serverId }),
  pickSshKey: () => tauriInvoke<string | null>('pick_ssh_key'),
  getPublicIp: () => tauriInvoke<string>('get_public_ip'),
  getIpCountry: (ip: string) => tauriInvoke<string | null>('get_ip_country', { ip }),
  testDns: (domain: string) => tauriInvoke<DiagnosticResult>('test_dns', { domain }),
  testEndpoint: (endpoint: string) => tauriInvoke<DiagnosticResult>('test_endpoint', { endpoint }),
  getRoutingStatus: () => tauriInvoke<RoutingProfile>('get_routing_status'),
  applyRoutingSettings: (profile: RoutingProfile) => tauriInvoke<RoutingProfile>('apply_routing_settings', { profile }),
  getLogs: () => tauriInvoke<LogEntry[]>('get_logs'),
  clearLogs: () => tauriInvoke<void>('clear_logs'),
  exportLogs: () => tauriInvoke<string>('export_logs'),
  getSettings: () => tauriInvoke<Record<string, string>>('get_settings'),
  saveSetting: (key: string, value: string) => tauriInvoke<void>('save_setting', { key, value }),
};

export function onTauriEvent<T>(event: string, handler: (payload: T) => void) {
  if (!isTauri()) return Promise.resolve(() => undefined);
  return listen<T>(event, ({ payload }) => handler(payload));
}
