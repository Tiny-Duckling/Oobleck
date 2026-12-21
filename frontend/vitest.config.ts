import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
	plugins: [svelte()],
	test: {
		environment: 'node',
		// The default forks pool relies on Node IPC; threads also run under Bun.
		pool: 'threads',
		include: ['src/**/*.{test,spec}.{js,ts}']
	}
});
