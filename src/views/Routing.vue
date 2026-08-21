<script setup lang="ts">
import { computed, ref } from 'vue';
import { Plus, Save, Trash2, X } from 'lucide-vue-next';
import RoutingModeSelector from '@/components/tunnel/RoutingModeSelector.vue';
import { useRoutingStore } from '@/stores/routing';
import { maskIpv4InText } from '@/utils/format';

type RuleType = 'ips' | 'subnets' | 'domains' | 'exclusions';

const routingStore = useRoutingStore();
const profile = computed(() => routingStore.profile);
const addingRule = ref(false);
const ruleType = ref<RuleType>('ips');
const ruleValue = ref('');
const message = ref<string | null>(null);

const groups = computed(() => [
  { label: 'IPs', key: 'ips' as const, items: profile.value.ips },
  { label: 'Subnets', key: 'subnets' as const, items: profile.value.subnets },
  { label: 'Domains', key: 'domains' as const, items: profile.value.domains },
  { label: 'Exclusions', key: 'exclusions' as const, items: profile.value.exclusions },
]);

function addRule() {
  const value = ruleValue.value.trim();
  if (!value) return;
  const list = profile.value[ruleType.value];
  if (!list.includes(value)) list.push(value);
  ruleValue.value = '';
  addingRule.value = false;
  message.value = null;
}

function removeRule(type: RuleType, value: string) {
  profile.value[type] = profile.value[type].filter((item) => item !== value);
}

async function saveRouting() {
  message.value = null;
  try {
    await routingStore.apply(structuredClone(profile.value));
    message.value = 'Routing settings saved. They will be used for the next tunnel connection.';
  } catch {
    message.value = routingStore.lastError;
  }
}
</script>

<template>
  <div class="space-y-lg">
    <div class="flex items-end justify-between gap-md">
      <div>
        <h2 class="mb-xs text-display-sm font-semibold text-on-surface">Routing Configuration</h2>
        <p class="text-body-md text-on-surface-variant">Manage how local network traffic is routed through SSH.</p>
      </div>
      <button class="flex items-center gap-2 rounded-lg bg-primary px-md py-2 text-label-md font-semibold text-on-primary disabled:opacity-50" :disabled="routingStore.saving" @click="saveRouting">
        <Save class="h-4 w-4" />
        {{ routingStore.saving ? 'Saving' : 'Save Routing' }}
      </button>
    </div>

    <p v-if="message" class="rounded-lg border border-outline-variant bg-surface-container px-md py-sm text-body-md" :class="routingStore.lastError ? 'text-error' : 'text-secondary'">{{ maskIpv4InText(message) }}</p>

    <div class="grid grid-cols-12 items-start gap-md">
      <section class="col-span-12 rounded-lg border border-outline-variant bg-surface-container-low p-sm lg:col-span-8">
        <div class="mb-md flex items-center justify-between">
          <h3 class="text-label-md font-bold uppercase text-primary">Routing Mode</h3>
          <span class="rounded-full bg-secondary-container px-2 py-0.5 font-mono text-code-sm text-on-secondary-container">ACTIVE: {{ profile.mode.replaceAll('_', ' ').toUpperCase() }}</span>
        </div>
        <RoutingModeSelector v-model="profile.mode" />
      </section>

      <aside class="col-span-12 rounded-lg border border-outline-variant bg-surface-container-low p-sm lg:col-span-4">
        <h3 class="mb-md text-label-md font-bold uppercase text-primary">DNS Protection</h3>
        <div class="space-y-md">
          <label class="flex items-center justify-between gap-md border-b border-outline-variant pb-md">
            <span><span class="block text-label-md font-semibold">Remote DNS</span><span class="text-body-sm text-on-surface-variant">Resolve DNS through the SSH server.</span></span>
            <input v-model="profile.remoteDns" type="checkbox" />
          </label>
          <label class="flex items-center justify-between gap-md">
            <span><span class="block text-label-md font-semibold">DNS Capture</span><span class="text-body-sm text-on-surface-variant">Capture local DNS requests.</span></span>
            <input v-model="profile.dnsEnabled" type="checkbox" />
          </label>
        </div>
      </aside>

      <section class="col-span-12 rounded-lg border border-outline-variant bg-surface-container-low p-sm">
        <div class="mb-md flex items-center justify-between">
          <h3 class="text-label-md font-bold uppercase text-primary">Targets and Exclusions</h3>
          <button v-if="!addingRule" class="flex items-center gap-2 rounded-lg border border-outline-variant bg-surface-container px-md py-2 text-label-md hover:bg-surface-container-high" @click="addingRule = true">
            <Plus class="h-4 w-4" /> Add Rule
          </button>
        </div>
        <form v-if="addingRule" class="mb-md flex gap-sm border-y border-outline-variant py-sm" @submit.prevent="addRule">
          <select v-model="ruleType" class="rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-2">
            <option value="ips">IP address</option>
            <option value="subnets">Subnet/CIDR</option>
            <option value="domains">Domain</option>
            <option value="exclusions">Exclusion</option>
          </select>
          <input v-model="ruleValue" required autofocus class="min-w-0 flex-1 rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-2 font-mono text-code-md" placeholder="Enter an IP, CIDR, or domain" />
          <button class="rounded-lg bg-primary px-md py-2 font-semibold text-on-primary">Add</button>
          <button type="button" class="rounded-lg border border-outline-variant p-2" title="Cancel" @click="addingRule = false"><X class="h-5 w-5" /></button>
        </form>
        <div class="grid grid-cols-1 gap-md md:grid-cols-4">
          <div v-for="group in groups" :key="group.key">
            <p class="mb-sm font-mono text-code-sm uppercase text-on-surface-variant">{{ group.label }}</p>
            <div class="space-y-sm">
              <div v-for="item in group.items" :key="item" class="flex min-w-0 items-center gap-sm rounded-md border border-outline-variant bg-surface-container px-sm py-2 font-mono text-code-sm">
                <span class="min-w-0 flex-1 break-all">{{ maskIpv4InText(item) }}</span>
                <button class="shrink-0 text-on-surface-variant hover:text-error" title="Remove rule" @click="removeRule(group.key, item)"><Trash2 class="h-4 w-4" /></button>
              </div>
              <p v-if="!group.items.length" class="text-body-sm text-outline">No rules</p>
            </div>
          </div>
        </div>
      </section>
    </div>
  </div>
</template>
