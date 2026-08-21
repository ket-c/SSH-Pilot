<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { LoaderCircle, ShieldCheck, Zap } from 'lucide-vue-next';
import LogViewer from '@/components/tunnel/LogViewer.vue';
import PublicIpCard from '@/components/tunnel/PublicIpCard.vue';
import StatusBadge from '@/components/ui/StatusBadge.vue';
import { api } from '@/services/tauri';
import { useConnectionStore } from '@/stores/connection';
import { useLogsStore } from '@/stores/logs';
import { usePublicIpStore } from '@/stores/public-ip';
import { useServerStore } from '@/stores/servers';
import { formatDuration, maskIpv4InText } from '@/utils/format';

const connectionStore = useConnectionStore();
const logsStore = useLogsStore();
const publicIpStore = usePublicIpStore();
const serverStore = useServerStore();

const snapshot = computed(() => connectionStore.snapshot);
const ispCountryCode = ref<string | null>(null);
const proxiedCountryCode = ref<string | null>(null);
const uptimeTick = ref(Date.now());
let uptimeTimer: number | null = null;
const selectedServer = computed(() =>
  snapshot.value.server ??
  serverStore.profiles.find((profile) => profile.id === serverStore.selectedId) ??
  serverStore.profiles[0] ??
  null,
);
const uptimeLabel = computed(() => {
  uptimeTick.value;
  return formatDuration(snapshot.value.connectedAt);
});
const overviewActivityLabel = computed(() => {
  switch (snapshot.value.status) {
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
const overviewActivityTone = computed(() => {
  if (snapshot.value.status === 'disconnecting') {
    return 'border border-error/40 bg-error-container text-on-error-container';
  }
  return 'border border-secondary/30 bg-secondary/12 text-secondary';
});
const serverAddress = computed(() => {
  const server = selectedServer.value;
  return server ? `${server.username}@${server.hostname}` : 'No tunnel selected';
});

async function lookupCountry(ip: string | null | undefined) {
  if (!ip) return null;
  try {
    return await api.getIpCountry(ip);
  } catch {
    return null;
  }
}

async function connectSelectedServer() {
  if (selectedServer.value) {
    await connectionStore.connect(selectedServer.value);
  }
}

watch(
  () => publicIpStore.displayIp,
  async (ip) => {
    ispCountryCode.value = await lookupCountry(ip);
  },
  { immediate: true },
);

watch(
  () => snapshot.value.publicIp,
  async (ip) => {
    proxiedCountryCode.value = await lookupCountry(ip);
  },
  { immediate: true },
);

onMounted(() => {
  uptimeTimer = window.setInterval(() => {
    uptimeTick.value = Date.now();
  }, 1000);
});

onBeforeUnmount(() => {
  if (uptimeTimer !== null) window.clearInterval(uptimeTimer);
});
</script>

<template>
  <div class="space-y-lg">
    <PublicIpCard
      :isp-ip="publicIpStore.displayIp"
      :proxied-ip="snapshot.publicIp ?? '---.---.---.---'"
      :server-name="selectedServer?.name ?? 'No active tunnel'"
      :server-address="serverAddress"
      :isp-country-code="ispCountryCode"
      :proxied-country-code="proxiedCountryCode"
      :refreshing="publicIpStore.loading"
      @refresh="publicIpStore.refresh"
    />

    <LogViewer :entries="logsStore.entries" compact />

    <section class="flex flex-col items-center justify-center gap-lg rounded-xl border border-outline-variant bg-surface-container-low p-lg">
      <div v-if="overviewActivityLabel" class="flex flex-col items-center gap-sm">
        <div class="flex items-center gap-3 rounded-full px-md py-2 font-mono text-code-sm" :class="overviewActivityTone">
          <LoaderCircle class="h-4 w-4 animate-spin" />
          <span>{{ overviewActivityLabel }}</span>
        </div>
      </div>
      <StatusBadge v-else :status="snapshot.status" />

      <button
        v-if="connectionStore.isConnected"
        class="rounded-lg border border-on-error-container/20 bg-error-container px-xl py-md text-center text-headline-md font-bold uppercase tracking-wider text-on-error-container shadow-lg transition-all hover:opacity-90 active:scale-95"
        @click="connectionStore.disconnect"
      >
        Disconnect Tunnel
      </button>

      <label v-if="!connectionStore.isConnected && serverStore.profiles.length > 1" class="w-full max-w-md">
        <span class="mb-xs block text-label-md text-on-surface-variant">SSH Tunnel</span>
        <select v-model="serverStore.selectedId" class="w-full rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-3 text-on-surface">
          <option v-for="server in serverStore.profiles" :key="server.id" :value="server.id">{{ server.name }} - {{ server.username }}@{{ maskIpv4InText(server.hostname) }}</option>
        </select>
      </label>
      <RouterLink v-if="!connectionStore.isConnected && !serverStore.profiles.length" to="/servers/new" class="rounded-lg bg-primary px-xl py-md text-headline-md font-bold text-on-primary">Add First Tunnel</RouterLink>
      <button
        v-if="!connectionStore.isConnected && serverStore.profiles.length > 0"
        class="rounded-lg px-xl py-md text-center text-headline-md font-bold uppercase tracking-wider transition-all active:scale-95"
        :class="connectionStore.isBusy || !selectedServer
          ? 'cursor-not-allowed border border-outline-variant bg-surface-container-high text-on-surface-variant opacity-60 shadow-none'
          : 'bg-secondary text-on-secondary shadow-lg shadow-secondary/20 hover:opacity-90'"
        :disabled="connectionStore.isBusy || !selectedServer"
        @click="connectSelectedServer"
      >
        Connect
      </button>

      <div class="flex items-center gap-2 font-mono text-code-sm text-on-surface-variant">
        <span>Uptime</span>
        <span class="font-semibold text-on-surface">{{ uptimeLabel }}</span>
      </div>

      <p v-if="snapshot.lastError" class="max-w-2xl text-center font-mono text-code-sm text-error">
        {{ maskIpv4InText(snapshot.lastError.message) }} {{ maskIpv4InText(snapshot.lastError.details ?? '') }}
      </p>
    </section>

    <footer class="flex flex-wrap gap-lg border-t border-outline-variant pt-sm font-mono text-code-sm text-on-surface-variant">
      <div class="flex items-center gap-2">
        <span class="h-2 w-2 rounded-full bg-secondary" />
        <span>Protocol: SSH-v2</span>
      </div>
      <div class="flex items-center gap-2">
        <ShieldCheck class="h-4 w-4" />
        <span>Encrypted SSH Tunnel</span>
      </div>
      <div class="flex items-center gap-2">
        <Zap class="h-4 w-4" />
        <span>Latency: {{ snapshot.latencyMs ?? '--' }}ms</span>
      </div>
    </footer>
  </div>
</template>
