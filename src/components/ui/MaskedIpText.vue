<script setup lang="ts">
import { computed, ref } from 'vue';
import { Eye, EyeOff } from 'lucide-vue-next';
import { maskIpv4InText } from '@/utils/format';

defineOptions({ inheritAttrs: true });

const props = withDefaults(
  defineProps<{
    value: string;
    placeholder?: string;
    defaultRevealed?: boolean;
  }>(),
  {
    placeholder: 'Unavailable',
    defaultRevealed: false,
  },
);

const revealed = ref(props.defaultRevealed);

const maskedValue = computed(() => maskIpv4InText(props.value));
const canToggle = computed(() => props.value.length > 0 && maskedValue.value !== props.value);
const displayValue = computed(() => {
  if (!props.value) return props.placeholder;
  return revealed.value ? props.value : maskedValue.value;
});
</script>

<template>
  <span class="inline-flex max-w-full items-center gap-1 align-middle">
    <span class="min-w-0 break-all">
      {{ displayValue }}
    </span>
    <button
      v-if="canToggle"
      type="button"
      class="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-md border border-outline-variant text-on-surface-variant transition-colors hover:bg-surface-container-high hover:text-primary"
      :aria-label="revealed ? 'Hide IP address' : 'Show IP address'"
      :title="revealed ? 'Hide IP address' : 'Show IP address'"
      @click.stop="revealed = !revealed"
    >
      <EyeOff v-if="revealed" class="h-3.5 w-3.5" />
      <Eye v-else class="h-3.5 w-3.5" />
    </button>
  </span>
</template>
