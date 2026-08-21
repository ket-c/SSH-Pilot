<script setup lang="ts">
import { computed, ref } from 'vue';
import { AlertTriangle, Filter, Pencil, Play, Plus, PowerOff, Trash2, Wifi, X } from 'lucide-vue-next';
import MaskedIpText from '@/components/ui/MaskedIpText.vue';
import StatusBadge from '@/components/ui/StatusBadge.vue';
import { api } from '@/services/tauri';
import { useConnectionStore } from '@/stores/connection';
import { useServerStore } from '@/stores/servers';
import { useUiStore } from '@/stores/ui';
import { maskIpv4InText } from '@/utils/format';
import type { DiagnosticResult, ServerProfile } from '@/types/connection';

const serverStore = useServerStore();
const connectionStore = useConnectionStore();
const uiStore = useUiStore();
const showFilters = ref(false);
const statusFilter = ref<'all' | 'connected' | 'disconnected'>('all');
const testResult = ref<DiagnosticResult | null>(null);
const testingId = ref<string | null>(null);
const deleteTarget = ref<ServerProfile | null>(null);

const filteredProfiles = computed(() => {
  const query = uiStore.searchQuery.trim().toLowerCase();
  return serverStore.profiles.filter((server) => {
    const connected = connectionStore.isConnected && connectionStore.snapshot.server?.id === server.id;
    const matchesStatus =
      statusFilter.value === 'all' ||
      (statusFilter.value === 'connected' && connected) ||
      (statusFilter.value === 'disconnected' && !connected);
    const haystack = [server.name, server.hostname, server.username, ...server.tags].join(' ').toLowerCase();
    return matchesStatus && (!query || haystack.includes(query));
  });
});

async function toggleConnection(server: ServerProfile) {
  const isCurrent = connectionStore.snapshot.server?.id === server.id && connectionStore.isConnected;
  if (isCurrent) await connectionStore.disconnect();
  else await connectionStore.connect(server);
}

async function testServer(server: ServerProfile) {
  testingId.value = server.id;
  testResult.value = null;
  try {
    testResult.value = await api.testSshConnection(server.id);
  } catch (error) {
    testResult.value = { ok: false, target: server.hostname, message: String(error), latencyMs: null };
  } finally {
    testingId.value = null;
  }
}

function promptRemoveServer(server: ServerProfile) {
  deleteTarget.value = server;
}

async function confirmRemoveServer() {
  const server = deleteTarget.value;
  if (!server) return;
  if (connectionStore.isConnected && connectionStore.snapshot.server?.id === server.id) {
    await connectionStore.disconnect();
  }
  await serverStore.remove(server.id);
  deleteTarget.value = null;
}

function isCurrentConnected(server: ServerProfile) {
  return connectionStore.isConnected && connectionStore.snapshot.server?.id === server.id;
}

function isLockedByActiveConnection(server: ServerProfile) {
  return connectionStore.isConnected && connectionStore.snapshot.server?.id !== server.id;
}
</script>

<template>
  <div class="space-y-lg">
    <div class="flex items-end justify-between gap-md">
      <div>
        <h2 class="mb-xs text-display-sm font-semibold text-on-surface">SSH Tunnels</h2>
        <p class="text-body-md text-on-surface-variant">Manage secure tunnel connections across your infrastructure.</p>
      </div>
      <div class="flex gap-sm">
        <button class="flex items-center gap-2 rounded-lg border border-outline-variant bg-surface-container-high px-md py-2 text-label-md hover:bg-surface-container-highest" @click="showFilters = !showFilters">
          <Filter class="h-4 w-4" />
          Filter
        </button>
        <RouterLink to="/servers/new" class="flex items-center gap-2 rounded-lg bg-primary px-lg py-2 text-label-md font-semibold text-on-primary hover:brightness-110">
          <Plus class="h-4 w-4" />
          Add Tunnel
        </RouterLink>
      </div>
    </div>

    <div v-if="showFilters" class="flex items-center gap-sm border-y border-outline-variant py-sm">
      <span class="text-label-md text-on-surface-variant">Status</span>
      <button
        v-for="option in ['all', 'connected', 'disconnected'] as const"
        :key="option"
        class="rounded-md px-md py-1.5 text-label-md capitalize"
        :class="statusFilter === option ? 'bg-primary text-on-primary' : 'bg-surface-container-high text-on-surface-variant'"
        @click="statusFilter = option"
      >
        {{ option }}
      </button>
    </div>

    <p v-if="testResult" class="rounded-lg border px-md py-sm font-mono text-code-sm" :class="testResult.ok ? 'border-secondary/40 bg-secondary/10 text-secondary' : 'border-error/40 bg-error/10 text-error'">
      {{ maskIpv4InText(testResult.message) }}<span v-if="testResult.latencyMs"> ({{ testResult.latencyMs }}ms)</span>
    </p>
    <p v-if="serverStore.lastError" class="text-error">{{ maskIpv4InText(serverStore.lastError) }}</p>

    <section class="overflow-hidden rounded-lg border border-outline-variant bg-surface-container">
      <table v-if="filteredProfiles.length" class="w-full border-collapse text-left">
        <thead class="bg-surface-container-high">
          <tr>
            <th class="px-md py-3 text-label-md font-semibold uppercase text-on-surface-variant">Tunnel Name</th>
            <th class="px-md py-3 text-label-md font-semibold uppercase text-on-surface-variant">Host/Port</th>
            <th class="px-md py-3 text-label-md font-semibold uppercase text-on-surface-variant">Tags</th>
            <th class="px-md py-3 text-label-md font-semibold uppercase text-on-surface-variant">Status</th>
            <th class="px-md py-3 text-right text-label-md font-semibold uppercase text-on-surface-variant">Actions</th>
          </tr>
        </thead>
        <tbody>
          <tr
            v-for="server in filteredProfiles"
            :key="server.id"
            class="border-t border-outline-variant transition-opacity"
            :class="isLockedByActiveConnection(server) ? 'cursor-not-allowed opacity-45' : 'hover:bg-surface-container-high/60'"
            @click="!isLockedByActiveConnection(server) && (serverStore.selectedId = server.id)"
          >
            <td class="px-sm py-sm">
              <p class="text-label-md font-bold text-on-surface">{{ server.name }}</p>
              <p class="font-mono text-code-sm text-on-surface-variant">{{ server.username }}</p>
            </td>
            <td class="px-sm py-sm font-mono text-code-md text-on-surface-variant">
              <MaskedIpText :value="server.hostname" class="font-mono text-code-md text-on-surface-variant" />
              :{{ server.port }}
            </td>
            <td class="px-sm py-sm">
              <div class="flex flex-wrap gap-xs">
                <span v-for="tag in server.tags" :key="tag" class="rounded bg-surface-container-highest px-2 py-1 font-mono text-code-sm text-on-surface-variant">{{ tag }}</span>
                <span v-if="!server.tags.length" class="text-on-surface-variant">-</span>
              </div>
            </td>
            <td class="px-sm py-sm">
              <StatusBadge :status="connectionStore.snapshot.server?.id === server.id ? connectionStore.snapshot.status : 'disconnected'" />
            </td>
            <td class="px-sm py-sm">
              <div class="flex justify-end gap-xs">
                <template v-if="isCurrentConnected(server)">
                  <button
                    class="inline-flex items-center gap-2 rounded-md bg-secondary px-md py-2 text-label-md font-semibold text-on-secondary hover:brightness-110 disabled:opacity-50"
                    :disabled="connectionStore.isBusy"
                    @click.stop="toggleConnection(server)"
                  >
                    <PowerOff class="h-4 w-4" />
                    Disconnect
                  </button>
                </template>
                <template v-else>
                  <button class="rounded-md border border-outline-variant p-2 text-on-surface-variant hover:text-primary disabled:cursor-not-allowed disabled:opacity-50" :title="testingId === server.id ? 'Testing SSH' : 'Test SSH'" :disabled="testingId !== null || isLockedByActiveConnection(server)" @click.stop="testServer(server)">
                    <Wifi class="h-4 w-4" :class="{ 'animate-pulse': testingId === server.id }" />
                  </button>
                  <RouterLink
                    :to="isLockedByActiveConnection(server) ? '#' : '/servers/' + server.id + '/edit'"
                    class="rounded-md border border-outline-variant p-2 text-on-surface-variant hover:text-primary"
                    :class="isLockedByActiveConnection(server) ? 'pointer-events-none opacity-50' : ''"
                    title="Edit tunnel"
                    @click.stop
                  >
                    <Pencil class="h-4 w-4" />
                  </RouterLink>
                  <button
                    class="inline-flex items-center gap-2 rounded-md bg-secondary px-md py-2 text-label-md font-semibold text-on-secondary hover:brightness-110 disabled:cursor-not-allowed disabled:opacity-50"
                    :disabled="connectionStore.isBusy || isLockedByActiveConnection(server)"
                    @click.stop="toggleConnection(server)"
                  >
                    <Play class="h-4 w-4" />
                    Connect
                  </button>
                  <button class="rounded-md border border-outline-variant p-2 text-on-surface-variant hover:border-error hover:text-error disabled:cursor-not-allowed disabled:opacity-50" title="Delete tunnel" :disabled="isLockedByActiveConnection(server)" @click.stop="promptRemoveServer(server)">
                    <Trash2 class="h-4 w-4" />
                  </button>
                </template>
              </div>
            </td>
          </tr>
        </tbody>
      </table>
      <div v-else class="flex min-h-64 flex-col items-center justify-center gap-md p-lg text-center">
        <p class="text-headline-md font-semibold text-on-surface">{{ serverStore.profiles.length ? 'No tunnels match the current filter' : 'No SSH tunnels configured' }}</p>
        <RouterLink v-if="!serverStore.profiles.length" to="/servers/new" class="rounded-lg bg-primary px-lg py-2 text-label-md font-semibold text-on-primary">Add First Tunnel</RouterLink>
      </div>
    </section>

    <div v-if="deleteTarget" class="fixed inset-0 z-50 flex items-center justify-center bg-scrim/60 px-md" @click.self="deleteTarget = null">
      <div class="w-full max-w-md rounded-lg border border-outline-variant bg-surface-container p-lg shadow-xl">
        <div class="flex items-start gap-md">
          <div class="rounded-full bg-error/10 p-2 text-error">
            <AlertTriangle class="h-5 w-5" />
          </div>
          <div class="min-w-0 flex-1">
            <h3 class="text-title-lg font-semibold text-on-surface">Delete tunnel?</h3>
            <p class="mt-1 text-body-md text-on-surface-variant">
              This will permanently remove "{{ deleteTarget.name }}".
            </p>
          </div>
        </div>
        <div class="mt-lg flex justify-end gap-sm">
          <button class="inline-flex items-center gap-2 rounded-lg border border-outline-variant px-md py-2 text-label-md text-on-surface-variant hover:bg-surface-container-high" @click="deleteTarget = null">
            <X class="h-4 w-4" />
            Cancel
          </button>
          <button class="inline-flex items-center gap-2 rounded-lg bg-error px-md py-2 text-label-md font-semibold text-on-error hover:brightness-110" @click="confirmRemoveServer">
            <Trash2 class="h-4 w-4" />
            Delete
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
