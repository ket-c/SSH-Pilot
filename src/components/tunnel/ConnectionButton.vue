<script setup lang="ts">
import { computed } from 'vue';
import { Power, PowerOff } from 'lucide-vue-next';
import { useConnectionStore } from '@/stores/connection';
import { useServerStore } from '@/stores/servers';

defineProps<{ compact?: boolean }>();

const connectionStore = useConnectionStore();
const serverStore = useServerStore();
const label = computed(() => {
  if (connectionStore.isBusy) return 'Working';
  return connectionStore.isConnected ? 'Disconnect' : 'Connect';
});

async function toggleConnection() {
  if (connectionStore.isConnected) {
    await connectionStore.disconnect();
    return;
  }
  const server =
    connectionStore.snapshot.server ??
    serverStore.profiles.find((profile) => profile.id === serverStore.selectedId) ??
    serverStore.profiles[0];
  if (server) await connectionStore.connect(server);
}
</script>

<template>
  <button
    class="inline-flex items-center justify-center gap-2 rounded-lg px-md py-2 text-label-md font-semibold transition-all active:scale-95 disabled:cursor-not-allowed disabled:opacity-60"
    :class="connectionStore.isConnected ? 'border border-outline-variant bg-surface-container-high text-on-surface hover:bg-surface-container-highest' : 'bg-secondary text-on-secondary hover:brightness-110'"
    :disabled="connectionStore.isBusy || (!connectionStore.isConnected && !serverStore.profiles.length)"
    @click="toggleConnection"
  >
    <PowerOff v-if="connectionStore.isConnected" class="h-4 w-4" />
    <Power v-else class="h-4 w-4" />
    <span>{{ compact ? label : `${label} Tunnel` }}</span>
  </button>
</template>
