<script setup lang="ts">
import { ref } from 'vue';
import { Copy, Globe, LoaderCircle, Network, Play, Terminal } from 'lucide-vue-next';
import { api } from '@/services/tauri';
import type { DiagnosticResult } from '@/types/connection';
import { maskIpv4InText } from '@/utils/format';

const endpoint = ref('https://api.ipify.org');
const domain = ref('example.com');
const result = ref<DiagnosticResult | null>(null);
const running = ref<'endpoint' | 'dns' | 'ip' | null>(null);
const copied = ref(false);

async function runDiagnostic(kind: 'endpoint' | 'dns' | 'ip') {
  running.value = kind;
  result.value = null;
  try {
    if (kind === 'endpoint') result.value = await api.testEndpoint(endpoint.value.trim());
    if (kind === 'dns') result.value = await api.testDns(domain.value.trim());
    if (kind === 'ip') {
      const ip = await api.getPublicIp();
      result.value = { ok: true, target: 'Public internet', message: 'Current public IP: ' + ip, latencyMs: null };
    }
  } catch (error) {
    result.value = {
      ok: false,
      target: kind === 'dns' ? domain.value : endpoint.value,
      message: getError(error),
      latencyMs: null,
    };
  } finally {
    running.value = null;
  }
}

async function copyResult() {
  if (!result.value) return;
  await navigator.clipboard.writeText(JSON.stringify(result.value, null, 2));
  copied.value = true;
  window.setTimeout(() => (copied.value = false), 1500);
}

function getError(error: unknown) {
  if (typeof error === 'object' && error && 'details' in error) return String(error.details);
  return String(error);
}
</script>

<template>
  <div class="space-y-lg">
    <div>
      <h2 class="mb-xs text-display-sm font-semibold text-on-surface">Developer Tools</h2>
      <p class="text-body-md text-on-surface-variant">Verify DNS, endpoint routing, and the public IP seen by external services.</p>
    </div>

    <div class="grid grid-cols-12 gap-md">
      <section class="col-span-12 rounded-lg border border-outline-variant bg-surface-container-low p-md lg:col-span-6">
        <div class="mb-md flex items-center gap-sm text-primary"><Globe class="h-5 w-5" /><h3 class="text-label-md font-bold uppercase">Endpoint Test</h3></div>
        <form class="flex gap-sm" @submit.prevent="runDiagnostic('endpoint')">
          <input v-model="endpoint" required type="url" class="min-w-0 flex-1 rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-2 font-mono text-code-md focus:border-primary focus:outline-none" />
          <button class="rounded-lg bg-primary px-md text-on-primary disabled:opacity-50" title="Test endpoint" :disabled="running !== null">
            <LoaderCircle v-if="running === 'endpoint'" class="h-4 w-4 animate-spin" /><Play v-else class="h-4 w-4" />
          </button>
        </form>
      </section>
      <section class="col-span-12 rounded-lg border border-outline-variant bg-surface-container-low p-md lg:col-span-6">
        <div class="mb-md flex items-center gap-sm text-primary"><Network class="h-5 w-5" /><h3 class="text-label-md font-bold uppercase">DNS Test</h3></div>
        <form class="flex gap-sm" @submit.prevent="runDiagnostic('dns')">
          <input v-model="domain" required class="min-w-0 flex-1 rounded-lg border border-outline-variant bg-surface-container-lowest px-md py-2 font-mono text-code-md focus:border-primary focus:outline-none" />
          <button class="rounded-lg bg-primary px-md text-on-primary disabled:opacity-50" title="Test DNS" :disabled="running !== null">
            <LoaderCircle v-if="running === 'dns'" class="h-4 w-4 animate-spin" /><Play v-else class="h-4 w-4" />
          </button>
        </form>
      </section>
    </div>

    <section class="rounded-lg border border-outline-variant bg-surface-container-low p-md">
      <div class="mb-md flex items-center justify-between">
        <div class="flex items-center gap-sm text-primary"><Terminal class="h-5 w-5" /><h3 class="text-label-md font-bold uppercase">Result</h3></div>
        <div class="flex gap-sm">
          <button class="rounded-lg border border-outline-variant px-md py-2 text-label-md hover:bg-surface-container-high disabled:opacity-50" :disabled="running !== null" @click="runDiagnostic('ip')">Check Public IP</button>
          <button class="rounded-lg border border-outline-variant p-2 text-on-surface-variant disabled:opacity-50" :title="copied ? 'Copied' : 'Copy result'" :disabled="!result" @click="copyResult"><Copy class="h-4 w-4" /></button>
        </div>
      </div>
      <div class="min-h-32 rounded-lg bg-surface-container-lowest p-sm font-mono text-code-md text-on-surface-variant">
        <p v-if="!result">Run a diagnostic to inspect routed behavior.</p>
        <template v-else>
          <p :class="result.ok ? 'text-secondary' : 'text-error'">{{ result.ok ? 'PASS' : 'FAIL' }}</p>
          <p class="mt-sm break-all">{{ maskIpv4InText(result.target) }}</p>
          <p class="mt-sm whitespace-pre-wrap break-words">{{ maskIpv4InText(result.message) }}</p>
          <p v-if="result.latencyMs !== null" class="mt-sm">{{ result.latencyMs }}ms</p>
        </template>
      </div>
    </section>
  </div>
</template>
