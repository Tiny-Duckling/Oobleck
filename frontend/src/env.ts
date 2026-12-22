import { defineEnvVars } from '@sveltejs/kit/env';

export const variables = defineEnvVars({
	BACKEND_URL: {
		description:
			'Backend origin used by the frontend server to proxy /api (e.g. http://backend:3000, no trailing slash).',
		schema: (value) => {
			if (value === undefined) return undefined;
			let url: URL;
			try {
				url = new URL(value);
			} catch {
				throw new Error('BACKEND_URL must be a valid http(s) origin');
			}
			if (url.protocol !== 'http:' && url.protocol !== 'https:') {
				throw new Error('BACKEND_URL must use http:// or https://');
			}
			if (url.origin !== value) {
				throw new Error(
					'BACKEND_URL must be an origin with no path, query, or trailing slash (e.g. http://backend:3000)'
				);
			}
			return value;
		}
	}
});
