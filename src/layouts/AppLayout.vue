<script setup lang="ts">
import { onMounted } from 'vue';
import { useRoute } from 'vue-router';
import SidebarNav from '@/components/layout/SidebarNav.vue';
import TopBar from '@/components/layout/TopBar.vue';
import { useConnectionStore } from '@/stores/connection';
import { useLogsStore } from '@/stores/logs';
import { usePublicIpStore } from '@/stores/public-ip';
import { useRoutingStore } from '@/stores/routing';
import { useServerStore } from '@/stores/servers';
import { useSettingsStore } from '@/stores/settings';

const connectionStore = useConnectionStore();
const serverStore = useServerStore();
const routingStore = useRoutingStore();
const logsStore = useLogsStore();
const publicIpStore = usePublicIpStore();
const settingsStore = useSettingsStore();
const route = useRoute();

onMounted(async () => {
  await Promise.all([
    connectionStore.registerEvents(),
    logsStore.registerEvents(),
  ]);
  await Promise.all([
    connectionStore.hydrate(),
    serverStore.hydrate(),
    routingStore.hydrate(),
    logsStore.hydrate(),
    publicIpStore.hydrate(),
    settingsStore.hydrate(),
  ]);
});
</script>

<template>
  <div class="flex h-screen overflow-hidden bg-background text-on-background">
    <SidebarNav />
    <div class="ml-sidebar flex h-screen flex-1 flex-col overflow-hidden">
      <TopBar v-if="route.name !== 'dashboard'" />
      <main class="custom-scrollbar flex-1 overflow-y-auto bg-background p-md">
        <div class="mx-auto max-w-[1120px]">
          <RouterView />
        </div>
      </main>
    </div>
  </div>
</template>
