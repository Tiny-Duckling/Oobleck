import type { Handle } from '@sveltejs/kit/hooks';
import { BACKEND_URL } from '$app/env/private';

const HOP_BY_HOP = new Set([
	'connection',
	'keep-alive',
	'proxy-authenticate',
	'proxy-authorization',
	'te',
	'trailer',
	'transfer-encoding',
	'upgrade'
]);

/**
 * Proxy /api requests to the backend at runtime so the browser stays on a
 * single origin (no CORS, no build-time VITE_API_BASE). In local dev the Vite
 * dev proxy handles /api before SvelteKit; this hook serves production.
 */
export const handle: Handle = async ({ event, resolve }) => {
	const { request, url } = event;
	if (url.pathname !== '/api' && !url.pathname.startsWith('/api/')) {
		return resolve(event);
	}

	if (!BACKEND_URL) {
		return Response.json({ error: 'BACKEND_URL is not set' }, { status: 500 });
	}

	const target = new URL(`${url.pathname}${url.search}`, BACKEND_URL);

	const headers = new Headers();
	for (const [name, value] of request.headers) {
		const lower = name.toLowerCase();
		// Let fetch derive Host/Content-Length/Accept-Encoding for the upstream.
		if (
			HOP_BY_HOP.has(lower) ||
			lower === 'host' ||
			lower === 'content-length' ||
			lower === 'accept-encoding'
		) {
			continue;
		}
		headers.append(name, value);
	}

	const init: RequestInit = { method: request.method, headers };
	if (request.method !== 'GET' && request.method !== 'HEAD') {
		init.body = await request.arrayBuffer();
	}

	let upstream: Response;
	try {
		upstream = await fetch(target, init);
	} catch {
		return Response.json({ error: 'backend unavailable' }, { status: 502 });
	}

	const responseHeaders = new Headers(upstream.headers);
	for (const name of [...responseHeaders.keys()]) {
		const lower = name.toLowerCase();
		// fetch decodes compressed bodies, so drop encoding/length headers.
		if (HOP_BY_HOP.has(lower) || lower === 'content-encoding' || lower === 'content-length') {
			responseHeaders.delete(name);
		}
	}

	return new Response(upstream.body, {
		status: upstream.status,
		statusText: upstream.statusText,
		headers: responseHeaders
	});
};
