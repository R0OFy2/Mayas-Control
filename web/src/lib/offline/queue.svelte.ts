// Fila offline da recepção (seção 4.3). Sem internet, as gravações do dia
// (venda de balcão, status e criação de agendamento) ficam num log local
// (IndexedDB) e sobem na ordem quando a conexão volta. Cada operação carrega
// um id criado no aparelho, então reenviar nunca duplica. O que o servidor
// recusar na volta (horário tomado, comanda já faturada) NÃO some: vira
// pendência de conferência até a pessoa dispensar.
import { api } from '#lib/api/client.ts';
import { toasts } from '#lib/stores/toast.svelte.ts';

export type Op = {
	id: string; method: 'POST' | 'PUT'; path: string; body: unknown; label: string; unit: string | null;
	at: number; state: 'pending' | 'conflict'; message?: string;
};

const DB = 'mayas-offline';
const STORE = 'ops';

function open(): Promise<IDBDatabase> {
	return new Promise((res, rej) => {
		const r = indexedDB.open(DB, 1);
		r.onupgradeneeded = () => r.result.createObjectStore(STORE, { keyPath: 'id' });
		r.onsuccess = () => res(r.result);
		r.onerror = () => rej(r.error);
	});
}
async function tx<T>(mode: IDBTransactionMode, fn: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
	const db = await open();
	return new Promise((res, rej) => {
		const t = db.transaction(STORE, mode);
		const r = fn(t.objectStore(STORE));
		t.oncomplete = () => { db.close(); res(r.result); };
		t.onerror = () => { db.close(); rej(t.error); };
	});
}

class Queue {
	ops = $state<Op[]>([]);
	online = $state(typeof navigator === 'undefined' ? true : navigator.onLine);
	syncing = $state(false);
	private timer: ReturnType<typeof setInterval> | null = null;

	get pending() { return this.ops.filter((o) => o.state === 'pending'); }
	get conflicts() { return this.ops.filter((o) => o.state === 'conflict'); }

	async init() {
		if (this.timer) return;
		await this.reload();
		addEventListener('online', () => { this.online = true; this.flush(); });
		addEventListener('offline', () => (this.online = false));
		this.timer = setInterval(() => { if (this.pending.length) this.flush(); }, 15000);
		if (this.pending.length) this.flush();
	}

	async reload() {
		const all = await tx<Op[]>('readonly', (s) => s.getAll() as IDBRequest<Op[]>).catch(() => [] as Op[]);
		this.ops = all.sort((a, b) => a.at - b.at);
	}

	async enqueue(o: Omit<Op, 'id' | 'at' | 'state' | 'unit'>) {
		const op: Op = { ...o, id: crypto.randomUUID(), at: Date.now(), state: 'pending', unit: localStorage.getItem('unit') };
		await tx('readwrite', (s) => s.put(plain(op)));
		await this.reload();
		return op;
	}

	async dismiss(id: string) {
		await tx('readwrite', (s) => s.delete(id));
		await this.reload();
	}

	/** Envia na ordem. Para na primeira falha de rede ou de sessão. */
	async flush() {
		if (this.syncing || !this.pending.length) return;
		this.syncing = true;
		let sent = 0;
		try {
			for (const op of this.pending) {
				let res: Response;
				try {
					const h: Record<string, string> = { accept: 'application/json', 'content-type': 'application/json' };
					if (op.unit) h['x-mayas-unit'] = op.unit;
					res = await fetch(`/api${op.path}`, { method: op.method, headers: h, body: JSON.stringify(op.body), credentials: 'same-origin' });
				} catch {
					break;
				}
				if (res.ok) { await tx('readwrite', (s) => s.delete(op.id)); sent++; continue; }
				if (res.status === 401 || res.status >= 500 || res.status === 503) break;
				const data = await res.json().catch(() => ({}));
				const message: string = data?.message ?? 'O sistema recusou este lançamento.';
				// Venda repetida: já tinha subido antes da queda de conexão.
				if (res.status === 409 && /já foi registrada/i.test(message)) { await tx('readwrite', (s) => s.delete(op.id)); sent++; continue; }
				await tx('readwrite', (s) => s.put(plain({ ...op, state: 'conflict', message })));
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
function plain<T>(v: T): T { return JSON.parse(JSON.stringify(v)); }

export async function postQueued<T>(path: string, body: unknown, label: string, method: 'POST' | 'PUT' = 'POST'): Promise<T | Queued> {
	const off = typeof navigator !== 'undefined' && !navigator.onLine;
	if (!off) {
		try {
			return await api<T>(path, { method, body });
		} catch (e) {
			if (!(e instanceof TypeError)) throw e;
		}
	}
	const op = await queue.enqueue({ method, path, body, label });
	return { queued: true, opId: op.id };
}

export const isQueued = (x: unknown): x is Queued => !!x && typeof x === 'object' && (x as Queued).queued === true;
