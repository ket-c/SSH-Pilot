<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { Download, Trash2 } from 'lucide-vue-next';
import LogViewer from '@/components/tunnel/LogViewer.vue';
import { useLogsStore } from '@/stores/logs';
import { useUiStore } from '@/stores/ui';

const logsStore = useLogsStore();
const uiStore = useUiStore();
const exportMessage = ref<string | null>(null);

const filteredEntries = computed(() => {
  const query = uiStore.searchQuery.trim().toLowerCase();
  if (!query) return logsStore.entries;
  return logsStore.entries.filter((entry) =>
    [entry.level, entry.target, entry.message].join(' ').toLowerCase().includes(query),
  );
});

onMounted(() => {
  void logsStore.hydrate();
});

async function clearLogs() {
  if (!window.confirm('Clear all application and tunnel logs?')) return;
  try {
    await logsStore.clear();
    exportMessage.value = null;
  } catch (error) {
    exportMessage.value = 'Could not clear logs: ' + String(error);
  }
}

async function exportLogs() {
  try {
    const path = await logsStore.exportAll();
    exportMessage.value = path ? 'Logs exported to ' + path : 'Export canceled.';
  } catch (error) {
    exportMessage.value = 'Could not export logs: ' + String(error);
  }
}
</script>

<template>
  <div class="space-y-lg">
    <div class="flex items-end justify-between">
      <div>
        <h2 class="mb-xs text-display-sm font-semibold text-on-surface">Logs</h2>
        <p class="text-body-md text-on-surface-variant">Application, SSH, routing, DNS, and tunnel lifecycle logs.</p>
      </div>
      <div class="flex gap-sm">
        <button class="flex items-center gap-2 rounded-lg border border-outline-variant px-md py-2 text-label-md hover:bg-surface-container-high" @click="clearLogs"><Trash2 class="h-4 w-4" />Clear</button>
        <button class="flex items-center gap-2 rounded-lg bg-primary px-md py-2 text-label-md font-semibold text-on-primary" @click="exportLogs"><Download class="h-4 w-4" />Export</button>
      </div>
    </div>
    <p v-if="exportMessage" class="break-all rounded-lg border border-outline-variant bg-surface-container px-md py-sm text-body-sm text-on-surface-variant">{{ exportMessage }}</p>
    <LogViewer :entries="filteredEntries" />
  </div>
</template>
