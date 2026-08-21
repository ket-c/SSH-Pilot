<template>
  <main class="flex min-h-screen items-center justify-center bg-background p-xl text-on-background">
    <section class="w-full max-w-2xl rounded-xl border border-outline-variant bg-surface-container-low p-lg">
      <p class="mb-sm font-mono text-code-sm uppercase tracking-wider text-primary">Welcome to SSHPilot</p>
      <h1 class="mb-md text-display-sm font-semibold">SSH-based traffic routing for whitelisted development workflows.</h1>
      <p class="text-body-md text-on-surface-variant">
        Add an SSH tunnel profile, choose a routing mode, verify the public IP, and keep local development traffic flowing through your trusted VPS.
      </p>
      <RouterLink to="/servers/new" class="mt-lg inline-flex rounded-lg bg-primary px-lg py-2 text-label-md font-semibold text-on-primary">
        Create First Tunnel
      </RouterLink>
    </section>
  </main>
</template>
