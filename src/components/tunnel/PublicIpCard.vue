<script setup lang="ts">
import { RefreshCw } from 'lucide-vue-next';
import CountryFlag from '@/components/ui/CountryFlag.vue';
import MaskedIpText from '@/components/ui/MaskedIpText.vue';

defineProps<{
  ispIp: string;
  proxiedIp: string | null;
  serverName: string;
  serverAddress: string;
  ispCountryCode: string | null;
  proxiedCountryCode: string | null;
  refreshing?: boolean;
}>();

const emit = defineEmits<{
  refresh: [];
}>();
</script>

<template>
  <section class="flex flex-wrap items-center justify-between gap-md rounded-xl border border-outline-variant bg-surface-container-low px-md py-4">
    <div class="flex flex-wrap items-center gap-lg py-1.5">
      <div class="flex flex-col gap-1">
        <div class="flex items-center gap-2">
          <span class="font-mono text-code-sm uppercase tracking-wider text-on-surface-variant">Original ISP Public IP</span>
          <button
            type="button"
            class="inline-flex h-6 w-6 items-center justify-center rounded-md border border-outline-variant text-on-surface-variant transition-colors hover:bg-surface-container-high hover:text-primary disabled:opacity-50"
            :disabled="refreshing"
            :title="refreshing ? 'Refreshing public IP' : 'Refresh public IP'"
            @click="emit('refresh')"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': refreshing }" />
          </button>
        </div>
        <div class="flex items-center gap-3">
          <CountryFlag :country-code="ispCountryCode" />
          <MaskedIpText class="text-display-sm font-bold text-on-surface" :placeholder="ispIp" :value="ispIp" default-revealed />
        </div>
      </div>
      <div class="h-12 border-r border-outline-variant" />
      <div class="flex flex-col gap-1">
        <span class="font-mono text-code-sm uppercase tracking-wider text-on-surface-variant">Proxied Public IP</span>
        <div class="flex items-center gap-3">
          <CountryFlag :country-code="proxiedCountryCode" />
          <MaskedIpText
            class="text-display-sm font-bold text-primary"
            :placeholder="proxiedIp ?? 'Not verified'"
            :value="proxiedIp ?? ''"
            default-revealed
          />
        </div>
      </div>
    </div>
    <div class="flex items-center gap-lg">
      <div class="flex flex-col text-right">
        <span class="font-mono text-code-sm uppercase tracking-wider text-on-surface-variant">{{ serverName }}</span>
        <MaskedIpText class="text-label-md font-bold text-secondary" :value="serverAddress" />
      </div>
    </div>
  </section>
</template>
