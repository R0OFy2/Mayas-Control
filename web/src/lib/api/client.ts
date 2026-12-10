/** Cliente da API. Erros chegam como `{ error, message, field? }`. */

export class ApiError extends Error {
	constructor(
		public readonly status: number,
		public readonly code: string,
		message: string,
		public readonly field?: string,
		public readonly body?: unknown
	) {
		super(message);
	}
}

type Opts = { method?: string; body?: unknown; signal?: AbortSignal };

let onUnauthorized: (() => void) | null = null;
export function setUnauthorizedHandler(fn: () => void) {
	onUnauthorized = fn;
}

// Leitura da cópia local (modo offline): registrada por lib/offline/replica.ts.
type OfflineReader = (path: string) => Promise<unknown>;
let offlineReader: OfflineReader | null = null;
export function setOfflineReader(fn: OfflineReader) {
	offlineReader = fn;
}

export async function api<T>(path: string, opts: Opts = {}): Promise<T> {
	const headers: Record<string, string> = { accept: 'application/json' };
	// Unidade escolhida no topo (multiunidade): listas e lançamentos seguem ela.
	const unit = typeof localStorage !== 'undefined' ? localStorage.getItem('unit') : null;
	if (unit) headers['x-mayas-unit'] = unit;
	let body: BodyInit | undefined;
	if (opts.body instanceof FormData) {
		body = opts.body;
	} else if (opts.body !== undefined) {
		headers['content-type'] = 'application/json';
		body = JSON.stringify(opts.body);
	}
	const method = opts.method ?? (opts.body === undefined ? 'GET' : 'POST');
	let res: Response;
	try {
		res = await fetch(`/api${path}`, { method, credentials: 'same-origin', headers, body, signal: opts.signal });
	} catch (e) {
		// Sem internet: leituras saem da cópia local, se houver.
		if (method === 'GET' && offlineReader && e instanceof TypeError) {
			const local = await offlineReader(path).catch(() => undefined);
			if (local !== undefined) return local as T;
		}
		throw e;
	}
	// A cópia do navegador não tinha esta tela: tenta a cópia local do aparelho.
	if (method === 'GET' && res.status === 503 && res.headers.get('x-mayas-offline') && offlineReader) {
		const local = await offlineReader(path).catch(() => undefined);
		if (local !== undefined) return local as T;
	}
	if (res.status === 204) return undefined as T;
	let data: unknown = null;
	const text = await res.text();
	if (text) {
		try {
			data = JSON.parse(text);
		} catch {
			data = text;
		}
	}
	if (!res.ok && res.status !== 300) {
		const b = (data ?? {}) as { error?: string; message?: string; field?: string };
		if (res.status === 401 && onUnauthorized && !path.startsWith('/auth/login')) onUnauthorized();
		throw new ApiError(res.status, b.error ?? 'http_error', b.message ?? res.statusText, b.field, data);
	}
	return data as T;
}

export const get = <T>(p: string) => api<T>(p);
export const post = <T>(p: string, body: unknown = {}) => api<T>(p, { method: 'POST', body });
export const put = <T>(p: string, body: unknown) => api<T>(p, { method: 'PUT', body });
export const patch = <T>(p: string, body: unknown) => api<T>(p, { method: 'PATCH', body });
export const del = <T = void>(p: string) => api<T>(p, { method: 'DELETE' });

/** UUID v7 gerado no cliente (convenção 7.1: permite criar offline). */
export function uuid7(): string {
	const ts = Date.now();
	const b = new Uint8Array(16);
	crypto.getRandomValues(b);
	b[0] = (ts / 2 ** 40) & 0xff;
	b[1] = (ts / 2 ** 32) & 0xff;
	b[2] = (ts >>> 24) & 0xff;
	b[3] = (ts >>> 16) & 0xff;
	b[4] = (ts >>> 8) & 0xff;
	b[5] = ts & 0xff;
	b[6] = (b[6]! & 0x0f) | 0x70;
	b[8] = (b[8]! & 0x3f) | 0x80;
	const h = [...b].map((x) => x.toString(16).padStart(2, '0')).join('');
	return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}

export function qs(params: Record<string, string | number | boolean | null | undefined>): string {
	const u = new URLSearchParams();
	for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== null && v !== '') u.set(k, String(v));
	const s = u.toString();
	return s ? `?${s}` : '';
}
