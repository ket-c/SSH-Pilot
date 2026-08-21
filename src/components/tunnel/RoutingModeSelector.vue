<script setup lang="ts">
import { Globe2, ListFilter, Network, ScanSearch, Split } from 'lucide-vue-next';
import type { RoutingMode } from '@/types/connection';

const model = defineModel<RoutingMode>({ required: true });

const modes = [
  { value: 'all', label: 'Route All Traffic', description: 'Route internet traffic through the SSH server.', icon: Globe2 },
  { value: 'selected_ips', label: 'Selected IPs', description: 'Only route explicit public IP addresses.', icon: ListFilter },
  { value: 'selected_subnets', label: 'Selected Subnets', description: 'Route CIDR networks through the tunnel.', icon: Network },
  { value: 'selected_domains', label: 'Selected Domains', description: 'Resolve and route only selected domain names.', icon: ScanSearch },
  { value: 'hybrid', label: 'Hybrid', description: 'Combine domains, IPs, subnets, and exclusions.', icon: Split },
] satisfies Array<{ value: RoutingMode; label: string; description: string; icon: unknown }>;
</script>

<template>
  <div class="grid grid-cols-1 gap-md md:grid-cols-2">
    <button
      type="button"
      v-for="mode in modes"
      :key="mode.value"
      class="relative flex items-start gap-3 rounded-lg border p-md text-left transition-all hover:border-primary/70"
      :class="model === mode.value ? 'border-primary bg-surface-container' : 'border-outline-variant bg-surface-container-low'"
      @click="model = mode.value"
    >
      <span class="rounded-lg bg-primary-container p-2 text-on-primary-container">
        <component :is="mode.icon" class="h-5 w-5" />
      </span>
      <span>
        <span class="block text-label-md font-bold text-on-surface">{{ mode.label }}</span>
        <span class="mt-xs block text-body-sm text-on-surface-variant">{{ mode.description }}</span>
      </span>
    </button>
  </div>
</template>
