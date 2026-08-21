<script setup lang="ts">
import { HelpCircle, RefreshCw, Search } from 'lucide-vue-next';
import { computed } from 'vue';
import { useRoute } from 'vue-router';
import ConnectionButton from '@/components/tunnel/ConnectionButton.vue';
import StatusBadge from '@/components/ui/StatusBadge.vue';
import { useConnectionStore } from '@/stores/connection';
import { useLogsStore } from '@/stores/logs';
import { useRoutingStore } from '@/stores/routing';
import { useServerStore } from '@/stores/servers';
import { useUiStore } from '@/stores/ui';

const connectionStore = useConnectionStore();
const status = computed(() => connectionStore.snapshot.status);
const serverStore = useServerStore();
const routingStore = useRoutingStore();
const logsStore = useLogsStore();
const uiStore = useUiStore();
const route = useRoute();
const refreshing = computed(() => serverStore.loading);
const showConnectionButton = computed(() => route.name !== 'servers');

async function refresh() {
  await Promise.all([
    connectionStore.hydrate(),
    serverStore.hydrate(),
    routingStore.hydrate(),
    logsStore.hydrate(),
  ]);
}
</script>

<template>
  <header class="flex h-16 items-center justify-between border-b border-outline-variant bg-surface px-md">
    <div class="relative w-full max-w-md">
      <Search class="absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-on-surface-variant" />
      <input
        v-model="uiStore.searchQuery"
        class="w-full rounded-lg border border-outline-variant bg-surface-container-lowest py-2 pl-10 pr-4 text-body-md text-on-surface transition-colors placeholder:text-on-surface-variant/60 focus:border-primary focus:outline-none"
        placeholder="Search profiles, IP addresses, routes, or logs..."
        type="search"
      />
    </div>
    <div class="ml-md flex items-center gap-md">
      <StatusBadge :status="status" />
      <button class="rounded-full p-2 text-on-surface-variant transition-colors hover:bg-surface-container-highest hover:text-primary" title="Refresh" @click="refresh">
        <RefreshCw class="h-5 w-5" :class="{ 'animate-spin': refreshing }" />
      </button>
      <button class="rounded-full p-2 text-on-surface-variant transition-colors hover:bg-surface-container-highest hover:text-primary" title="Help" @click="uiStore.helpOpen = true">
        <HelpCircle class="h-5 w-5" />
      </button>
      <template v-if="showConnectionButton">
        <div class="h-8 w-px bg-outline-variant" />
        <ConnectionButton compact />
      </template>
    </div>
  </header>
  <div v-if="uiStore.helpOpen" class="fixed inset-0 z-[100] flex items-center justify-center bg-black/60 p-lg" @click.self="uiStore.helpOpen = false">
    <section class="w-full max-w-lg rounded-lg border border-outline-variant bg-surface-container p-lg shadow-2xl">
      <h2 class="text-headline-md font-bold text-on-surface">SSHPilot Help</h2>
      <p class="mt-sm text-body-md text-on-surface-variant">Create an SSH profile, test its credentials, then connect. macOS asks for administrator access because sshuttle must install temporary packet-filter rules.</p>
      <button class="mt-lg rounded-lg bg-primary px-md py-2 text-label-md font-semibold text-on-primary" @click="uiStore.helpOpen = false">Close</button>
    </section>
  </div>
</template>
