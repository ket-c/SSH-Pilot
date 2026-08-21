import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { api } from '@/services/tauri';

export const usePublicIpStore = defineStore('publicIp', () => {
  const ispPublicIp = ref('Checking...');
  const loading = ref(false);
  const loaded = ref(false);
  const lastError = ref<string | null>(null);

  const displayIp = computed(() => ispPublicIp.value);

  async function hydrate() {
    if (loaded.value) return;
    await refresh();
  }

  async function refresh() {
    loading.value = true;
    lastError.value = null;
    try {
      ispPublicIp.value = await api.getPublicIp();
      loaded.value = true;
    } catch {
      ispPublicIp.value = 'Unavailable';
      lastError.value = 'Unable to refresh public IP.';
      loaded.value = true;
    } finally {
      loading.value = false;
    }
  }

  return {
    ispPublicIp,
    displayIp,
    loading,
    lastError,
    hydrate,
    refresh,
  };
});
