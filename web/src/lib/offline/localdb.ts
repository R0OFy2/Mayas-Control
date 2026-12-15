// Ponte para o banco SQLite do aparelho (worker). `ready()` diz se o banco
// local está de pé; sem ele (sem OPFS) o app usa o IndexedDB como plano B.
type Row = Record<string, unknown>;
type Pending = { res: (r: Row[]) => void; rej: (e: Error) => void };

class LocalDb {
	private worker: Worker | null = null;
	private seq = 0;
	private waiting = new Map<number, Pending>();
	private up: Promise<boolean> | null = null;

	private spawn(): Worker {
		const w = new Worker(new URL('./localdb.worker.ts', import.meta.url), { type: 'module' });
		w.onmessage = (e: MessageEvent<{ id: number; rows?: Row[]; error?: string }>) => {
			const p = this.waiting.get(e.data.id);
			if (!p) return;
			this.waiting.delete(e.data.id);
			if (e.data.error) p.rej(new Error(e.data.error));
			else p.res(e.data.rows ?? []);
		};
		w.onerror = () => {
			for (const p of this.waiting.values()) p.rej(new Error('worker-caiu'));
			this.waiting.clear();
		};
		return w;
	}

	private call(msg: { sql: string; bind?: unknown[]; many?: string[] }): Promise<Row[]> {
		this.worker ??= this.spawn();
		const id = ++this.seq;
		return new Promise((res, rej) => {
			this.waiting.set(id, { res, rej });
			this.worker!.postMessage({ id, ...msg });
		});
	}

	/** O banco local abriu? (uma vez por aba; falha rápido sem OPFS) */
	ready(): Promise<boolean> {
		if (typeof Worker === 'undefined' || typeof navigator === 'undefined' || !navigator.storage?.getDirectory) return Promise.resolve(false);
		this.up ??= this.call({ sql: '__persistent__' }).then((r) => r[0]?.persistent === true).catch(() => false);
		return this.up;
	}

	query<T = Row>(sql: string, bind: unknown[] = []): Promise<T[]> {
		return this.call({ sql, bind }) as Promise<T[]>;
	}

	/** Vários comandos numa transação só. */
	batch(statements: string[]): Promise<void> {
		return this.call({ sql: '', many: statements }).then(() => undefined);
	}
}

export const localdb = new LocalDb();

/** Texto SQL literal seguro (para montar lotes em `batch`). */
export const lit = (v: string | number | null): string => (v === null ? 'NULL' : typeof v === 'number' ? String(v) : `'${v.replace(/'/g, "''")}'`);
