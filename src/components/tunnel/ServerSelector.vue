<script setup lang="ts">
import type { ServerProfile } from '@/types/connection';
import { maskIpv4InText } from '@/utils/format';

defineProps<{ servers: ServerProfile[] }>();
const model = defineModel<string>({ required: true });
</script>

<template>
  <select
    v-model="model"
    class="rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-2 font-mono text-code-md text-on-surface focus:border-primary focus:outline-none"
  >
    <option v-for="server in servers" :key="server.id" :value="server.id">
      {{ server.name }} - {{ server.username }}@{{ maskIpv4InText(server.hostname) }}
    </option>
  </select>
</template>
