<script setup lang="ts">
import { computed } from 'vue';
import type { ConnectionStatus } from '@/types/connection';
import { statusLabel } from '@/utils/format';

const props = defineProps<{ status: ConnectionStatus | string }>();

const tone = computed(() => {
  if (props.status === 'connected') return 'bg-secondary text-on-secondary status-pulse';
  if (props.status === 'error') return 'bg-danger text-white';
  if (props.status === 'reconnecting') return 'bg-warning text-black';
  if (['disconnected', 'disconnecting'].includes(props.status)) {
    return 'border border-error/40 bg-error-container text-on-error-container';
  }
  return 'bg-primary text-on-primary';
});
</script>

<template>
  <span class="inline-flex items-center gap-2 rounded-full px-3 py-1 font-mono text-code-sm uppercase tracking-wide" :class="tone">
    <span class="h-2 w-2 rounded-full bg-current" />
    {{ statusLabel(status) }}
  </span>
</template>
