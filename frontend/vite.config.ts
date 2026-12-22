import adapter from '@sveltejs/adapter-bun';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

export default defineConfig({
	plugins: [
		sveltekit({
			adapter: adapter(),
			compilerOptions: {
				// Force runes mode for the project, except for libraries. Can be removed in svelte 6.
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},
			csrf: {
				// /api is proxied transparently to the backend, which authenticates
				// with bearer tokens (not cookies). SvelteKit's form CSRF gate would
				// otherwise reject bodyless/non-JSON POSTs before hooks.server.ts runs.
				trustedOrigins: ['*']
			}
		})
	],

	server: {
		// Dev convenience: forward /api to the local backend so the relative
		// API base (see src/lib/api.ts) works during development.
		proxy: {
			'/api': 'http://localhost:3000'
		}
	}
});
