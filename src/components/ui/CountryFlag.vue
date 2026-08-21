<script setup lang="ts">
import { computed } from 'vue';

const props = defineProps<{
  countryCode: string | null;
}>();

const flag = computed(() => {
  const code = props.countryCode?.trim().toUpperCase();
  if (!code || code.length !== 2 || !/^[A-Z]{2}$/.test(code)) return '—';
  const base = 0x1f1e6;
  return String.fromCodePoint(...code.split('').map((char) => base + char.charCodeAt(0) - 65));
});
</script>

<template>
  <span
    class="inline-flex h-8 w-8 items-center justify-center rounded-md border border-outline-variant bg-surface-container-high text-lg leading-none"
    :title="countryCode ? `Country ${countryCode}` : 'Country unavailable'"
    aria-hidden="true"
  >
    {{ flag }}
  </span>
</template>
