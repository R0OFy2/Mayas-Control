// Fila offline da recepção (seção 4.3). Sem internet, as gravações do dia
// (venda de balcão, status e criação de agendamento) viram operações num log
// local, cada uma com um relógio lógico híbrido (o mesmo código do servidor,
// em WebAssembly). O log fica no SQLite do aparelho (OPFS) e, onde não há OPFS,
// no IndexedDB. Na volta da conexão o log sobe em lote para `POST /sync/push`
// e o servidor aplica na ordem do relógio, com as regras de conflito por
// entidade. Cada operação tem id criado no aparelho, então reenviar nunca
// duplica. O que o servidor barrar NÃO some: vira pendência de conferência.
import { api } from '#lib/api/client.ts';
import { toasts } from '#lib/stores/toast.svelte.ts';
import { localdb } from './localdb.ts';
import { deviceId, nextHlc, receiveHlc, sortOps } from './sync.ts';

export type Kind = 'quick_sale' | 'appointment_create' | 'appointment_status';
export type Op = {
	id: string; hlc: string; kind: Kind; entity_id: string | null; label: string; payload: unknown;
	unit: string | null; at: number; state: 'pending' | 'conflict'; message?: string;
};
type Stored = Op & { store?: 'sql' | 'idb' };

// ---- Armazenamento: SQLite (OPFS) e, como plano B, IndexedDB ----
const IDB = 'mayas-offline';
const IDB_STORE = 'ops';

function idbOpen(): Promise<IDBDatabase> {
	return new Promise((res, rej) => {
		const r = indexedDB.open(IDB, 1);
		r.onupgradeneeded = () => r.result.createObjectStore(IDB_STORE, { keyPath: 'id' });
		r.onsuccess = () => res(r.result);
		r.onerror = () => rej(r.error);
	});
}
async function idbTx<T>(mode: IDBTransactionMode, fn: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
	const db = await idbOpen();
	return new Promise((res, rej) => {
		const t = db.transaction(IDB_STORE, mode);
		const r = fn(t.objectStore(IDB_STORE));
		t.oncomplete = () => { db.close(); res(r.result); };
		t.onerror = () => { db.close(); rej(t.error); };
	});
}
const plain = <T>(v: T): T => JSON.parse(JSON.stringify(v));

/** Caminho da API → operação do protocolo (lista fechada). */
export function classify(path: string): { kind: Kind; entity: string | null } | null {
	if (path === '/orders/quick') return { kind: 'quick_sale', entity: null };
	if (path === '/agenda/appointments') return { kind: 'appointment_create', entity: null };
	const m = /^\/agenda\/appointments\/([0-9a-f-]{36})\/status$/.exec(path);
	return m ? { kind: 'appointment_status', entity: m[1] ?? null } : null;
}

// Fila antiga (antes do SQLite): tinha método, caminho e corpo.
function legacy(o: Record<string, unknown>): Op | null {
	if ('kind' in o) return o as unknown as Op;
	const c = classify(String(o.path ?? ''));
	if (!c) return null;
	return { id: String(o.id), hlc: '', kind: c.kind, entity_id: c.entity, label: String(o.label ?? ''), payload: o.body, unit: typeof o.unit === 'string' ? o.unit : null, at: Number(o.at ?? 0), state: (o.state as Op['state']) ?? 'pending', message: o.message as string | undefined };
}

async function sqlAll(): Promise<Stored[]> {
	if (!(await localdb.ready())) return [];
	const rows = await localdb.query<{ json: string }>('SELECT json FROM ops').catch(() => []);
	return rows.map((r) => ({ ...(JSON.parse(r.json) as Op), store: 'sql' as const }));
}
async function idbAll(): Promise<Stored[]> {
	const raw = await idbTx<Record<string, unknown>[]>('readonly', (s) => s.getAll() as IDBRequest<Record<string, unknown>[]>).catch(() => []);
	return raw.map(legacy).filter((o): o is Op => !!o).map((o) => ({ ...o, store: 'idb' as const }));
}
async function put(op: Op, store: 'sql' | 'idb') {
	const clean = plain({ ...op, store: undefined });
	if (store === 'sql') {
		await localdb.query('INSERT INTO ops (id, hlc, state, json) VALUES (?, ?, ?, ?) ON CONFLICT(id) DO UPDATE SET state = excluded.state, json = excluded.json', [op.id, op.hlc, op.state, JSON.stringify(clean)]);
	} else {
		await idbTx('readwrite', (s) => s.put(clean));
	}
}
async function del(id: string, store: 'sql' | 'idb') {
	if (store === 'sql') await localdb.query('DELETE FROM ops WHERE id = ?', [id]);
	else await idbTx('readwrite', (s) => s.delete(id));
}

type PushResult = { results: { id: string; status: 'applied' | 'duplicate' | 'conflict' | 'rejected'; message?: string }[]; server_hlc: string; stopped: string | null };

class Queue {
	ops = $state<Stored[]>([]);
	online = $state(typeof navigator === 'undefined' ? true : navigator.onLine);
	syncing = $state(false);
	/** Onde o log fica neste aparelho. */
	storage = $state<'sqlite' | 'indexeddb' | ''>('');
	private timer: ReturnType<typeof setInterval> | null = null;

	get pending() { return this.ops.filter((o) => o.state === 'pending'); }
	get conflicts() { return this.ops.filter((o) => o.state === 'conflict'); }

	async init() {
		if (this.timer) return;
		this.storage = (await localdb.ready()) ? 'sqlite' : 'indexeddb';
		await this.reload();
		addEventListener('online', () => { this.online = true; this.flush(); });
		addEventListener('offline', () => (this.online = false));
		this.timer = setInterval(() => { if (this.pending.length) this.flush(); }, 15000);
		if (this.pending.length) this.flush();
	}

	async reload() {
		const [a, b] = await Promise.all([sqlAll(), idbAll()]);
		this.ops = [...a, ...b].sort((x, y) => x.at - y.at);
	}

	async enqueue(kind: Kind, entity: string | null, label: string, payload: unknown): Promise<Op> {
		const op: Op = { id: crypto.randomUUID(), hlc: await nextHlc(), kind, entity_id: entity, label, payload: plain(payload), unit: localStorage.getItem('unit'), at: Date.now(), state: 'pending' };
		await put(op, (await localdb.ready()) ? 'sql' : 'idb');
		await this.reload();
		return op;
	}

	async dismiss(id: string) {
		const o = this.ops.find((x) => x.id === id);
		if (o) await del(id, o.store ?? 'idb');
		await this.reload();
	}

	/** Envia o log em lote, na ordem do relógio lógico. Para na primeira falha de rede ou de sessão. */
	async flush() {
		if (this.syncing || !this.pending.length) return;
		this.syncing = true;
		let sent = 0;
		try {
			// Operações antigas (sem relógio) ganham um agora, na ordem em que foram feitas.
			for (const o of this.pending) if (!o.hlc) { o.hlc = await nextHlc(); await put(o, o.store ?? 'idb'); }
			const ordered = await sortOps(this.pending);
			const byUnit = new Map<string | null, Stored[]>();
			for (const o of ordered) byUnit.set(o.unit, [...(byUnit.get(o.unit) ?? []), o]);
			outer: for (const [unit, list] of byUnit) {
				for (let i = 0; i < list.length; i += 100) {
					const batch = list.slice(i, i + 100);
					let res: Response;
					try {
						const h: Record<string, string> = { accept: 'application/json', 'content-type': 'application/json' };
						if (unit) h['x-mayas-unit'] = unit;
						res = await fetch('/api/sync/push', {
							method: 'POST', headers: h, credentials: 'same-origin',
							body: JSON.stringify({ device_id: deviceId(), ops: batch.map((o) => ({ id: o.id, hlc: o.hlc, kind: o.kind, entity_id: o.entity_id, label: o.label, payload: o.payload })) })
						});
					} catch {
						break outer;
					}
					if (!res.ok) break outer;
					const out = (await res.json()) as PushResult;
					await receiveHlc(out.server_hlc);
					for (const r of out.results) {
						const o = batch.find((x) => x.id === r.id);
						if (!o) continue;
						if (r.status === 'applied' || r.status === 'duplicate') { await del(o.id, o.store ?? 'idb'); sent++; }
						else await put({ ...o, state: 'conflict', message: r.message ?? 'O sistema recusou este lançamento.' }, o.store ?? 'idb');
					}
					if (out.stopped || out.results.length < batch.length) break outer;
				}
			}
		} finally {
			this.syncing = false;
			await this.reload();
		}
		if (sent) {
			toasts.show(sent === 1 ? '1 lançamento feito sem internet foi enviado' : `${sent} lançamentos feitos sem internet foram enviados`);
			dispatchEvent(new CustomEvent('mayas:synced'));
		}
		if (this.conflicts.length) dispatchEvent(new CustomEvent('mayas:conflicts'));
	}
}

export const queue = new Queue();

export type Queued = { queued: true; opId: string };

/** POST com fila: sem rede, guarda no aparelho e devolve `{ queued: true }`. */
export async function postQueued<T>(path: string, body: unknown, label: string, method: 'POST' | 'PUT' = 'POST'): Promise<T | Queued> {
	const off = typeof navigator !== 'undefined' && !navigator.onLine;
	if (!off) {
		try {
			return await api<T>(path, { method, body });
		} catch (e) {
			if (!(e instanceof TypeError)) throw e;
		}
	}
	const c = method === 'POST' ? classify(path) : null;
	if (!c) throw new TypeError('Sem internet: esta ação precisa de conexão.');
	const op = await queue.enqueue(c.kind, c.entity, label, body);
	return { queued: true, opId: op.id };
}

export const isQueued = (x: unknown): x is Queued => !!x && typeof x === 'object' && (x as Queued).queued === true;
