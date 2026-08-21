export type ConnectionStatus =
  | 'disconnected'
  | 'preparing'
  | 'authenticating'
  | 'connecting'
  | 'establishing_tunnel'
  | 'applying_routes'
  | 'verifying'
  | 'connected'
  | 'reconnecting'
  | 'disconnecting'
  | 'error';

export type AuthMethod = 'ssh_agent' | 'private_key';
export type RoutingMode = 'all' | 'selected_ips' | 'selected_subnets' | 'selected_domains' | 'hybrid';

export interface ServerProfile {
  id: string;
  name: string;
  hostname: string;
  port: number;
  username: string;
  authMethod: AuthMethod;
  privateKeyPath: string | null;
  routingMode: RoutingMode;
  dnsEnabled: boolean;
  autoReconnect: boolean;
  tags: string[];
  lastConnectedAt: string | null;
  status: 'available' | 'connected' | 'error' | 'disabled';
}

export interface ConnectionSnapshot {
  status: ConnectionStatus;
  server: ServerProfile | null;
  connectedAt: string | null;
  publicIp: string | null;
  serverIp: string | null;
  latencyMs: number | null;
  uploadBytes: number;
  downloadBytes: number;
  lastError: AppError | null;
}

export interface AppError {
  code: string;
  message: string;
  details?: string | null;
}

export interface LogEntry {
  id: string;
  level: 'DEBUG' | 'INFO' | 'WARN' | 'ERROR';
  message: string;
  target: string;
  timestamp: string;
}

export interface RoutingProfile {
  id: string;
  name: string;
  mode: RoutingMode;
  ips: string[];
  subnets: string[];
  domains: string[];
  exclusions: string[];
  dnsEnabled: boolean;
  remoteDns: boolean;
}

export interface DiagnosticResult {
  ok: boolean;
  target: string;
  message: string;
  latencyMs: number | null;
}
