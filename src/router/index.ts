import { createRouter, createWebHistory } from 'vue-router';
import AppLayout from '@/layouts/AppLayout.vue';

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    {
      path: '/',
      component: AppLayout,
      children: [
        { path: '', name: 'dashboard', component: () => import('@/views/Dashboard.vue') },
        { path: 'servers', name: 'servers', component: () => import('@/views/Servers.vue') },
        { path: 'servers/new', name: 'server-new', component: () => import('@/views/ServerForm.vue') },
        { path: 'servers/:id/edit', name: 'server-edit', component: () => import('@/views/ServerForm.vue') },
        { path: 'routing', name: 'routing', component: () => import('@/views/Routing.vue') },
        { path: 'developer-tools', name: 'developer-tools', component: () => import('@/views/DeveloperTools.vue') },
        { path: 'logs', name: 'logs', component: () => import('@/views/Logs.vue') },
        { path: 'settings', name: 'settings', component: () => import('@/views/Settings.vue') },
      ],
    },
    { path: '/onboarding', name: 'onboarding', component: () => import('@/views/Onboarding.vue') },
  ],
});
