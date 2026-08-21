import { defineStore } from 'pinia';
import { ref } from 'vue';
import { api, desktopAvailable } from '@/services/tauri';
import type { ServerProfile } from '@/types/connection';

export const useServerStore = defineStore('servers', () => {
  const profiles = ref<ServerProfile[]>([]);
  const selectedId = ref('');
  const loading = ref(false);
  const lastError = ref<string | null>(null);

  async function hydrate() {
    if (!desktopAvailable) return;
    loading.value = true;
    lastError.value = null;
    try {
      profiles.value = await api.listServerProfiles();
      if (!profiles.value.some((profile) => profile.id === selectedId.value)) {
        selectedId.value = profiles.value[0]?.id ?? '';
      }
    } catch (error) {
      profiles.value = [];
      lastError.value = errorMessage(error);
    } finally {
      loading.value = false;
    }
  }

  async function save(profile: ServerProfile) {
    const existing = profiles.value.some((item) => item.id === profile.id);
    const saved = existing ? await api.updateServerProfile(profile) : await api.createServerProfile(profile);
    profiles.value = existing ? profiles.value.map((item) => (item.id === saved.id ? saved : item)) : [saved, ...profiles.value];
    selectedId.value = saved.id;
    return saved;
  }

  async function remove(serverId: string) {
    lastError.value = null;
    try {
      await api.deleteServerProfile(serverId);
      profiles.value = profiles.value.filter((item) => item.id !== serverId);
      if (selectedId.value === serverId) selectedId.value = profiles.value[0]?.id ?? '';
    } catch (error) {
      lastError.value = errorMessage(error);
    }
  }

  return {
    profiles,
    selectedId,
    loading,
    lastError,
    hydrate,
    save,
    remove,
  };
});

function errorMessage(error: unknown) {
  if (typeof error === 'object' && error && 'details' in error) return String(error.details);
  return String(error);
}
