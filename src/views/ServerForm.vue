<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { ArrowLeft, FolderOpen, Save, Wifi } from 'lucide-vue-next';
import CredentialMethodSelector from '@/components/tunnel/CredentialMethodSelector.vue';
import RoutingModeSelector from '@/components/tunnel/RoutingModeSelector.vue';
import { api } from '@/services/tauri';
import { useServerStore } from '@/stores/servers';
import type { DiagnosticResult, ServerProfile } from '@/types/connection';

const serverStore = useServerStore();
const route = useRoute();
const router = useRouter();
const profile = reactive<ServerProfile>(emptyProfile());
const tagsText = ref('');
const saving = ref(false);
const testing = ref(false);
const formError = ref<string | null>(null);
const testResult = ref<DiagnosticResult | null>(null);
const isEditing = computed(() => typeof route.params.id === 'string');

function resetProfile() {
  Object.assign(profile, emptyProfile());
  tagsText.value = '';
  formError.value = null;
  testResult.value = null;
}

async function loadProfileForRoute() {
  resetProfile();
  if (!isEditing.value) return;
  if (!serverStore.profiles.length) await serverStore.hydrate();
  const existing = serverStore.profiles.find((item) => item.id === route.params.id);
  if (!existing) {
    formError.value = 'This SSH tunnel no longer exists.';
    return;
  }
  Object.assign(profile, structuredClone(existing));
  tagsText.value = existing.tags.join(', ');
}

watch(() => route.params.id, loadProfileForRoute, { immediate: true });

async function persistProfile() {
  formError.value = null;
  profile.name = profile.name.trim();
  profile.hostname = profile.hostname.trim();
  profile.username = profile.username.trim();
  profile.tags = tagsText.value.split(',').map((tag) => tag.trim()).filter(Boolean);
  return serverStore.save({ ...profile, tags: [...profile.tags] });
}

async function saveProfile() {
  saving.value = true;
  try {
    await persistProfile();
    await router.push('/servers');
  } catch (error) {
    formError.value = getError(error);
  } finally {
    saving.value = false;
  }
}

async function testConnection() {
  testing.value = true;
  testResult.value = null;
  try {
    const saved = await persistProfile();
    testResult.value = await api.testSshConnection(saved.id);
  } catch (error) {
    testResult.value = { ok: false, target: profile.hostname, message: getError(error), latencyMs: null };
  } finally {
    testing.value = false;
  }
}

async function browseKey() {
  try {
    const path = await api.pickSshKey();
    if (path) profile.privateKeyPath = path;
  } catch (error) {
    formError.value = getError(error);
  }
}

function emptyProfile(): ServerProfile {
  return {
    id: crypto.randomUUID(),
    name: '',
    hostname: '',
    port: 22,
    username: 'root',
    authMethod: 'ssh_agent',
    privateKeyPath: null,
    routingMode: 'all',
    dnsEnabled: true,
    autoReconnect: true,
    tags: [],
    lastConnectedAt: null,
    status: 'available',
  };
}

function getError(error: unknown) {
  if (typeof error === 'object' && error && 'details' in error) return String(error.details);
  return String(error);
}
</script>

<template>
  <div class="mx-auto max-w-3xl space-y-md">
    <div class="flex items-center gap-sm">
      <RouterLink to="/servers" class="rounded-full p-2 hover:bg-surface-container-high" title="Back to SSH tunnels">
        <ArrowLeft class="h-5 w-5" />
      </RouterLink>
      <div>
        <h1 class="text-display-sm font-semibold text-on-surface">{{ isEditing ? 'Edit SSH Tunnel' : 'New SSH Tunnel' }}</h1>
        <p class="text-body-md text-on-surface-variant">Configure a secure tunnel to your remote infrastructure.</p>
      </div>
    </div>

    <form class="relative overflow-hidden rounded-lg border border-outline-variant bg-surface-container-low p-md" @submit.prevent="saveProfile">
      <div class="grid grid-cols-1 gap-md md:grid-cols-12">
        <label class="flex flex-col gap-xs md:col-span-12">
          <span class="text-label-md font-semibold uppercase text-on-surface-variant">Tunnel Name</span>
          <input v-model="profile.name" required class="rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-2.5 text-on-surface focus:border-primary focus:outline-none" placeholder="Payment API Server" />
        </label>
        <label class="flex flex-col gap-xs md:col-span-5">
          <span class="text-label-md font-semibold uppercase text-on-surface-variant">SSH Username</span>
          <input v-model="profile.username" required autocomplete="username" autocapitalize="none" spellcheck="false" class="rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-2.5 font-mono text-code-md focus:border-primary focus:outline-none" placeholder="root" />
          <span class="text-body-sm text-on-surface-variant">Usernames are case-sensitive.</span>
        </label>
        <label class="flex flex-col gap-xs md:col-span-5">
          <span class="text-label-md font-semibold uppercase text-on-surface-variant">SSH Host Address</span>
          <input v-model="profile.hostname" required autocapitalize="none" spellcheck="false" class="rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-2.5 font-mono text-code-md focus:border-primary focus:outline-none" placeholder="203.0.113.50" />
        </label>
        <label class="flex flex-col gap-xs md:col-span-2">
          <span class="text-label-md font-semibold uppercase text-on-surface-variant">Port</span>
          <input v-model.number="profile.port" required min="1" max="65535" type="number" class="rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-2.5 font-mono text-code-md focus:border-primary focus:outline-none" />
        </label>
        <div class="md:col-span-12">
          <span class="mb-sm block text-label-md font-semibold uppercase text-on-surface-variant">Credential Method</span>
          <CredentialMethodSelector v-model="profile.authMethod" />
        </div>
        <label v-if="profile.authMethod === 'private_key'" class="flex flex-col gap-xs md:col-span-12">
          <span class="text-label-md font-semibold uppercase text-on-surface-variant">Private Key</span>
          <span class="flex gap-sm">
            <input v-model="profile.privateKeyPath" required class="min-w-0 flex-1 rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-2.5 font-mono text-code-md focus:border-primary focus:outline-none" placeholder="~/.ssh/id_ed25519" />
            <button type="button" class="rounded-lg border border-outline-variant px-md text-on-surface-variant hover:text-primary" title="Select private key" @click="browseKey"><FolderOpen class="h-5 w-5" /></button>
          </span>
        </label>
        <label class="flex flex-col gap-xs md:col-span-12">
          <span class="text-label-md font-semibold uppercase text-on-surface-variant">Tags</span>
          <input v-model="tagsText" class="rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-2.5 text-on-surface focus:border-primary focus:outline-none" placeholder="payments, production, whitelist" />
        </label>
        <div class="md:col-span-12">
          <span class="mb-sm block text-label-md font-semibold uppercase text-on-surface-variant">Routing Mode</span>
          <RoutingModeSelector v-model="profile.routingMode" />
        </div>
      </div>

      <p v-if="formError" class="mt-md rounded-lg border border-error/40 bg-error/10 p-sm text-body-md text-error">{{ formError }}</p>
      <p v-if="testResult" class="mt-md rounded-lg border p-sm text-body-md" :class="testResult.ok ? 'border-secondary/40 bg-secondary/10 text-secondary' : 'border-error/40 bg-error/10 text-error'">
        {{ testResult.message }}<span v-if="testResult.latencyMs"> ({{ testResult.latencyMs }}ms)</span>
      </p>

      <div class="mt-md flex flex-wrap items-center justify-between gap-md border-t border-outline-variant pt-sm">
        <div class="flex gap-md">
          <label class="flex items-center gap-sm text-label-md text-on-surface-variant"><input v-model="profile.dnsEnabled" type="checkbox" /> Remote DNS</label>
          <label class="flex items-center gap-sm text-label-md text-on-surface-variant"><input v-model="profile.autoReconnect" type="checkbox" /> Auto reconnect</label>
        </div>
        <div class="flex gap-sm">
          <button type="button" class="flex items-center gap-2 rounded-lg border border-outline-variant px-lg py-2 text-label-md font-semibold text-on-surface disabled:opacity-50" :disabled="testing || saving" @click="testConnection">
            <Wifi class="h-4 w-4" :class="{ 'animate-pulse': testing }" />
            {{ testing ? 'Testing' : 'Test SSH' }}
          </button>
          <button type="submit" class="flex items-center gap-2 rounded-lg bg-primary px-lg py-2 text-label-md font-semibold text-on-primary disabled:opacity-50" :disabled="saving || testing">
            <Save class="h-4 w-4" />
            {{ saving ? 'Saving' : 'Save Tunnel' }}
          </button>
        </div>
      </div>
    </form>
  </div>
</template>
