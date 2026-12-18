/// <reference types="@sveltejs/kit" />
/// <reference no-default-lib="true"/>
/// <reference lib="esnext" />
/// <reference lib="webworker" />
// Modo offline da recepção (seção 4.3): a casca do app fica guardada e as
// leituras do dia (agenda, serviços, produtos, formas de pagamento, caixa)
// viram cópia local quando a rede cai. Gravações nunca passam por aqui: a
// fila offline do app (lib/offline) cuida delas.
import { immutable, assets } from '$app/manifest';
import { version } from '$app/env';

const sw = self as unknown as ServiceWorkerGlobalScope;
const SHELL = `mayas-shell-${version}`;
const DATA = 'mayas-data-v1';
const STATIC = new Set([...immutable, ...assets].map((x) => '/' + x.path.replace(/^\//, '')));

sw.addEventListener('install', (e) => {
	e.waitUntil(
		(async () => {
			const c = await caches.open(SHELL);
			await c.addAll([...STATIC, '/']);
			await sw.skipWaiting();
		})()
	);
});

sw.addEventListener('activate', (e) => {
	e.waitUntil(
		(async () => {
			for (const k of await caches.keys()) if (k.startsWith('mayas-shell-') && k !== SHELL) await caches.delete(k);
			await sw.clients.claim();
		})()
	);
});

// Nunca guardar: acesso público, autenticação e tempo real.
const SKIP = [/^\/api\/public\//, /^\/api\/auth\/(login|logout|signup)/, /^\/api\/staff\//, /^\/api\/partners\//];

// A cópia é separada por unidade escolhida (x-mayas-unit).
function dataKey(req: Request): string {
	const u = new URL(req.url);
	const unit = req.headers.get('x-mayas-unit');
	if (unit) u.searchParams.set('__u', unit);
	return u.toString();
}

async function apiFirstNetwork(req: Request): Promise<Response> {
	const cache = await caches.open(DATA);
	try {
		const res = await fetch(req);
		if (res.ok) await cache.put(dataKey(req), res.clone());
		return res;
	} catch {
		const hit = await cache.match(dataKey(req));
		if (hit) {
			const h = new Headers(hit.headers);
			h.set('x-mayas-offline', '1');
			return new Response(hit.body, { status: hit.status, headers: h });
		}
		return new Response(JSON.stringify({ error: 'offline', message: 'Sem conexão e sem cópia desta tela.' }), {
			status: 503,
			headers: { 'content-type': 'application/json', 'x-mayas-offline': '1' }
		});
	}
}

sw.addEventListener('fetch', (e) => {
	const req = e.request;
	if (req.method !== 'GET') return;
	const url = new URL(req.url);
	if (url.origin !== sw.location.origin) return;

	if (url.pathname.startsWith('/api/')) {
		if (SKIP.some((r) => r.test(url.pathname))) return;
		e.respondWith(apiFirstNetwork(req));
		return;
	}
	if (STATIC.has(url.pathname)) {
		e.respondWith(caches.match(url.pathname).then((r) => r ?? fetch(req)));
		return;
	}
	// Telas do app: rede primeiro; sem rede, a casca guardada (SPA).
	if (req.mode === 'navigate') {
		if (/^\/(s|horario|recibo|avaliar|assinatura|ficha|termo|contrato|comissao|retrospectiva|espera|checkin|recepcao|status|backoffice|desenvolvedores)(\/|$)/.test(url.pathname)) return;
		e.respondWith(
			fetch(req).catch(async () => (await caches.match('/')) ?? new Response('Sem conexão.', { status: 503 }))
		);
	}
});

sw.addEventListener('message', (e) => {
	if (e.data === 'clear-data') e.waitUntil(caches.delete(DATA));
});
