import { defineStore } from 'pinia';
import { ref } from 'vue';
import { api, desktopAvailable } from '@/services/tauri';

export const useSettingsStore = defineStore('settings', () => {
  const autoLaunch = ref(false);
  const minimizeToTray = ref(false);
  const ipCheckServices = ref(['https://api.ipify.org', 'https://ifconfig.me/ip']);
  const saving = ref(false);
  const saved = ref(false);
  const lastError = ref<string | null>(null);

  async function hydrate() {
    if (!desktopAvailable) return;
    try {
      const values = await api.getSettings();
      autoLaunch.value = values.autoLaunch === 'true';
      minimizeToTray.value = values.minimizeToTray === 'true';
      if (values.ipCheckServices) {
        const parsed = JSON.parse(values.ipCheckServices);
        if (Array.isArray(parsed)) ipCheckServices.value = parsed;
      }
    } catch (error) {
      lastError.value = String(error);
    }
  }

  async function save() {
    saving.value = true;
    saved.value = false;
    lastError.value = null;
    try {
      const services = ipCheckServices.value.map((service) => service.trim()).filter(Boolean);
      if (!services.length) throw new Error('Add at least one public IP verification service.');
      for (const service of services) {
        const url = new URL(service);
        if (!['http:', 'https:'].includes(url.protocol)) {
          throw new Error('Verification services must use HTTP or HTTPS.');
        }
      }
      await Promise.all([
        api.saveSetting('autoLaunch', String(autoLaunch.value)),
        api.saveSetting('minimizeToTray', String(minimizeToTray.value)),
        api.saveSetting('ipCheckServices', JSON.stringify(services)),
      ]);
      ipCheckServices.value = services;
      saved.value = true;
    } catch (error) {
      lastError.value = String(error);
    } finally {
      saving.value = false;
    }
  }

  function addIpService() {
    ipCheckServices.value.push('');
    saved.value = false;
  }

  function removeIpService(index: number) {
    ipCheckServices.value.splice(index, 1);
    saved.value = false;
  }

  return {
    autoLaunch,
    minimizeToTray,
    ipCheckServices,
    saving,
    saved,
    lastError,
    hydrate,
    save,
    addIpService,
    removeIpService,
  };
});
