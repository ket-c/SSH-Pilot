<script setup lang="ts">
import { computed } from 'vue';
import { LoaderCircle } from 'lucide-vue-next';
import type { ConnectionStatus, LogEntry } from '@/types/connection';
import { maskIpv4InText } from '@/utils/format';

const props = defineProps<{
  entries: LogEntry[];
  compact?: boolean;
  connectionStatus?: ConnectionStatus | null;
}>();

const activityLabel = computed(() => {
  switch (props.connectionStatus) {
    case 'preparing':
      return 'Preparing tunnel...';
    case 'authenticating':
      return 'Authenticating tunnel...';
    case 'connecting':
      return 'Connecting tunnel...';
    case 'establishing_tunnel':
      return 'Establishing tunnel...';
    case 'applying_routes':
      return 'Applying routes...';
    case 'verifying':
      return 'Verifying public IP...';
    case 'disconnecting':
      return 'Disconnecting tunnel...';
    default:
      return null;
  }
});

function levelClass(level: LogEntry['level']) {
  return {
    DEBUG: 'text-outline',
    INFO: 'text-secondary',
    WARN: 'text-warning',
    ERROR: 'text-error',
  }[level];
}
</script>

<template>
  <section
    class="flex flex-col overflow-hidden rounded-xl border border-outline-variant bg-surface-container"
    :class="compact ? 'h-[160px] min-h-[120px] max-h-[420px] resize-y' : ''"
  >
    <div class="flex items-center justify-between border-b border-outline-variant bg-surface-container-high px-md py-sm">
      <p class="text-label-md font-bold uppercase tracking-wider">Session Logs</p>
      <span class="font-mono text-code-sm text-on-surface-variant">Last update: live</span>
    </div>
    <div v-if="activityLabel" class="flex items-center gap-2 border-b border-outline-variant bg-surface-container-highest px-md py-2 font-mono text-code-sm text-primary">
      <LoaderCircle class="h-4 w-4 animate-spin" />
      <span>{{ activityLabel }}</span>
    </div>
    <div
      class="custom-scrollbar min-h-0 space-y-2 overflow-y-auto bg-surface-container-lowest p-md font-mono text-code-sm"
      :class="compact ? 'flex-1' : 'h-[calc(100vh-230px)]'"
    >
      <div v-for="entry in entries" :key="entry.id" class="grid grid-cols-[140px_70px_90px_1fr] gap-sm">
        <span class="text-on-surface-variant">{{ new Date(entry.timestamp).toLocaleTimeString() }}</span>
        <span :class="levelClass(entry.level)">{{ entry.level }}</span>
        <span class="text-primary">{{ maskIpv4InText(entry.target) }}</span>
        <span class="text-on-surface-variant">{{ maskIpv4InText(entry.message) }}</span>
      </div>
      <p v-if="!entries.length" class="py-xl text-center text-on-surface-variant">No log entries yet.</p>
    </div>
  </section>
</template>
