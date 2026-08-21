<script setup lang="ts">
import { Plus, Save, Trash2 } from 'lucide-vue-next';
import { useSettingsStore } from '@/stores/settings';
import { maskIpv4InText } from '@/utils/format';

const settings = useSettingsStore();
</script>

<template>
  <div class="space-y-lg">
    <div class="flex items-end justify-between gap-md">
      <div>
        <h2 class="mb-xs text-display-sm font-semibold text-on-surface">Settings</h2>
        <p class="text-body-md text-on-surface-variant">Configure application behavior and verification services.</p>
      </div>
      <button class="flex items-center gap-2 rounded-lg bg-primary px-md py-2 text-label-md font-semibold text-on-primary disabled:opacity-50" :disabled="settings.saving" @click="settings.save">
        <Save class="h-4 w-4" /> {{ settings.saving ? 'Saving' : 'Save Settings' }}
      </button>
    </div>

    <p v-if="settings.saved" class="rounded-lg border border-secondary/40 bg-secondary/10 px-md py-sm text-secondary">Settings saved.</p>
    <p v-if="settings.lastError" class="rounded-lg border border-error/40 bg-error/10 px-md py-sm text-error">{{ maskIpv4InText(settings.lastError) }}</p>

    <section class="rounded-lg border border-outline-variant bg-surface-container-low p-md">
      <h3 class="mb-md text-label-md font-bold uppercase text-primary">Application</h3>
      <div class="divide-y divide-outline-variant">
        <label class="flex items-center justify-between py-sm"><span><span class="block font-semibold">Minimize to tray</span><span class="text-body-sm text-on-surface-variant">Keep active tunnels running when the window closes.</span></span><input v-model="settings.minimizeToTray" type="checkbox" /></label>
        <label class="flex items-center justify-between py-sm"><span><span class="block font-semibold">Launch at login</span><span class="text-body-sm text-on-surface-variant">Open SSHPilot after signing in.</span></span><input v-model="settings.autoLaunch" type="checkbox" /></label>
      </div>
    </section>

    <section class="rounded-lg border border-outline-variant bg-surface-container-low p-md">
      <div class="mb-md flex items-center justify-between">
        <h3 class="text-label-md font-bold uppercase text-primary">Public IP Verification</h3>
        <button class="flex items-center gap-2 rounded-lg border border-outline-variant px-md py-2 text-label-md" @click="settings.addIpService"><Plus class="h-4 w-4" /> Add Service</button>
      </div>
      <div class="space-y-sm">
        <div v-for="(_, index) in settings.ipCheckServices" :key="index" class="flex gap-sm">
          <input v-model="settings.ipCheckServices[index]" type="url" class="min-w-0 flex-1 rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-2 font-mono text-code-md focus:border-primary focus:outline-none" />
          <button class="rounded-lg border border-outline-variant p-2 text-on-surface-variant hover:text-error" title="Remove service" :disabled="settings.ipCheckServices.length === 1" @click="settings.removeIpService(index)"><Trash2 class="h-4 w-4" /></button>
        </div>
      </div>
    </section>
  </div>
</template>
