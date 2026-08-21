export function formatBytes(bytes: number): string {
  if (bytes === 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  const index = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  return `${(bytes / 1024 ** index).toFixed(index === 0 ? 0 : 1)} ${units[index]}`;
}

export function formatDuration(startIso: string | null): string {
  if (!startIso) return '00:00:00';
  const seconds = Math.max(0, Math.floor((Date.now() - new Date(startIso).getTime()) / 1000));
  const h = Math.floor(seconds / 3600).toString().padStart(2, '0');
  const m = Math.floor((seconds % 3600) / 60).toString().padStart(2, '0');
  const s = Math.floor(seconds % 60).toString().padStart(2, '0');
  return `${h}:${m}:${s}`;
}

export function statusLabel(status: string): string {
  return status.replaceAll('_', ' ');
}

const IPV4_PATTERN = /\b(?:\d{1,3}\.){3}\d{1,3}\b/g;

export function maskIpv4InText(value: string): string {
  return value.replace(IPV4_PATTERN, (match) => {
    const [first] = match.split('.');
    return `${first}.x.x.x`;
  });
}
