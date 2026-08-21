<script setup lang="ts">
import { KeyRound, ShieldCheck } from 'lucide-vue-next';
import type { AuthMethod } from '@/types/connection';

const model = defineModel<AuthMethod>({ required: true });

const methods = [
  { value: 'ssh_agent', label: 'System SSH / Agent', icon: ShieldCheck },
  { value: 'private_key', label: 'Custom Private Key', icon: KeyRound },
] satisfies Array<{ value: AuthMethod; label: string; icon: unknown }>;
</script>

<template>
  <div class="grid grid-cols-1 gap-sm md:grid-cols-2">
    <button
      type="button"
      v-for="method in methods"
      :key="method.value"
      class="flex items-center justify-center gap-2 rounded-lg border px-md py-3 text-label-md transition-colors"
      :class="model === method.value ? 'border-primary bg-surface-container-high text-primary' : 'border-outline-variant bg-surface-container-lowest text-on-surface-variant hover:bg-surface-container-high'"
      @click="model = method.value"
    >
      <component :is="method.icon" class="h-4 w-4" />
      {{ method.label }}
    </button>
  </div>
</template>
