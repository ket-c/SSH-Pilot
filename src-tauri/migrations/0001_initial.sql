CREATE TABLE IF NOT EXISTS server_profiles (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  hostname TEXT NOT NULL,
  port INTEGER NOT NULL DEFAULT 22,
  username TEXT NOT NULL,
  auth_method TEXT NOT NULL,
  private_key_path TEXT,
  routing_mode TEXT NOT NULL DEFAULT 'all',
  dns_enabled INTEGER NOT NULL DEFAULT 1,
  auto_reconnect INTEGER NOT NULL DEFAULT 1,
  tags TEXT NOT NULL DEFAULT '[]',
  last_connected_at TEXT,
  status TEXT NOT NULL DEFAULT 'available',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS routing_profiles (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  mode TEXT NOT NULL,
  ips TEXT NOT NULL DEFAULT '[]',
  subnets TEXT NOT NULL DEFAULT '[]',
  domains TEXT NOT NULL DEFAULT '[]',
  exclusions TEXT NOT NULL DEFAULT '[]',
  dns_enabled INTEGER NOT NULL DEFAULT 1,
  remote_dns INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS app_settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS connection_history (
  id TEXT PRIMARY KEY,
  server_profile_id TEXT NOT NULL,
  started_at TEXT NOT NULL,
  ended_at TEXT,
  public_ip TEXT,
  exit_reason TEXT,
  error_code TEXT,
  FOREIGN KEY(server_profile_id) REFERENCES server_profiles(id)
);
