<script setup lang="ts">
import {
  Gauge,
  HardDrive,
  ListPlus,
  Plus,
  Router,
  Settings,
  Terminal,
} from 'lucide-vue-next';
import logoSrc from '@/assets/sshpilot-logo.png';

const navItems = [
  { label: 'Dashboard', to: '/', icon: Gauge },
  { label: 'SSH Profiles', to: '/servers', icon: HardDrive },
  { label: 'Routing', to: '/routing', icon: Router },
  { label: 'Dev Tools', to: '/developer-tools', icon: Terminal },
  { label: 'Logs', to: '/logs', icon: ListPlus },
  { label: 'Settings', to: '/settings', icon: Settings },
];
</script>

<template>
  <aside class="fixed left-0 top-0 z-50 flex h-full w-sidebar flex-col border-r border-outline-variant bg-surface-container-low py-md">
    <div class="mb-xl px-md">
      <img
        :src="logoSrc"
        alt="SSHPilot"
        class="w-full max-w-[196px] rounded-lg object-contain"
      />
      <p class="mt-sm text-label-md font-semibold text-on-surface-variant opacity-70">v2.4.0-stable</p>
    </div>

    <nav class="flex flex-1 flex-col gap-1 px-2">
      <RouterLink
        v-for="item in navItems"
        :key="item.to"
        :to="item.to"
        custom
      >
        <template #default="{ href, navigate, isActive, isExactActive }">
          <a
            :href="href"
            class="mx-1 flex items-center gap-3 rounded-lg px-md py-sm text-label-md transition-colors hover:bg-surface-container-highest"
            :class="item.to === '/' ? (isExactActive ? 'bg-secondary-container text-white hover:bg-secondary-container' : 'text-on-surface-variant') : (isActive ? 'bg-secondary-container text-white hover:bg-secondary-container' : 'text-on-surface-variant')"
            @click="navigate"
          >
            <component :is="item.icon" class="h-5 w-5" />
            <span>{{ item.label }}</span>
          </a>
        </template>
      </RouterLink>
    </nav>

    <div class="mt-auto px-md">
      <RouterLink
        to="/servers/new"
        class="flex w-full items-center justify-center gap-2 rounded-lg bg-primary py-sm text-label-md font-semibold text-on-primary transition-all hover:brightness-110 active:scale-95"
      >
        <Plus class="h-4 w-4" />
        <span>New Tunnel</span>
      </RouterLink>
    </div>
  </aside>
</template>
