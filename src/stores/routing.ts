import { defineStore } from 'pinia';
import { ref } from 'vue';
import { api, desktopAvailable } from '@/services/tauri';
import type { RoutingProfile } from '@/types/connection';

export const useRoutingStore = defineStore('routing', () => {
  const profile = ref<RoutingProfile>({
    id: 'default-routing',
    name: 'Default routing',
    mode: 'all',
    ips: [],
    subnets: [],
    domains: [],
    exclusions: ['127.0.0.0/8', '::1/128'],
    dnsEnabled: true,
    remoteDns: true,
  });
  const saving = ref(false);
  const lastError = ref<string | null>(null);

  async function hydrate() {
    if (!desktopAvailable) return;
    try {
      profile.value = await api.getRoutingStatus();
    } catch (error) {
      lastError.value = String(error);
    }
  }

  async function apply(next: RoutingProfile) {
    saving.value = true;
    lastError.value = null;
    try {
      profile.value = await api.applyRoutingSettings(next);
    } catch (error) {
      lastError.value = String(error);
      throw error;
    } finally {
      saving.value = false;
    }
  }

  return { profile, saving, lastError, hydrate, apply };
});
