// Relógio lógico híbrido e regras do mayas-sync, compilados para WebAssembly
// (o mesmo código do servidor). Carrega sob demanda, uma vez.
import init, { SyncClock, sort_ops_json, sale_totals_json, slot_clash_json, status_can_change, status_conflict_text } from './wasm/mayas_wasm.js';
import wasmUrl from './wasm/mayas_wasm_bg.wasm?url';
import { localdb } from './localdb.ts';

let loading: Promise<void> | null = null;
export const wasmReady = () => (loading ??= init({ module_or_path: wasmUrl }).then(() => undefined));

/** Identificador deste aparelho (UUID), criado uma vez. */
export function deviceId(): string {
	let d = localStorage.getItem('device_id');
	if (!d) {
		d = crypto.randomUUID();
		localStorage.setItem('device_id', d);
	}
	return d;
}

let clock: SyncClock | null = null;
let chain: Promise<unknown> = Promise.resolve();
const lastKey = 'hlc_last';

async function loadClock(): Promise<SyncClock> {
	if (clock) return clock;
	await wasmReady();
	let last = localStorage.getItem(lastKey) ?? '';
	if (await localdb.ready()) {
		const r = await localdb.query<{ v: string }>('SELECT v FROM meta WHERE k = ?', [lastKey]).catch(() => []);
		if (r[0]?.v && r[0].v > last) last = r[0].v;
	}
	clock = new SyncClock(deviceId(), last);
	return clock;
}

async function persist(c: SyncClock) {
	const v = c.last();
	localStorage.setItem(lastKey, v);
	if (await localdb.ready()) await localdb.query('INSERT INTO meta (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v', [lastKey, v]).catch(() => []);
}

/** Próximo relógio lógico deste aparelho (em fila, para nunca repetir). */
export function nextHlc(): Promise<string> {
	const p = chain.then(async () => {
		const c = await loadClock();
		const h = c.tick(Date.now());
		await persist(c);
		return h;
	});
	chain = p.catch(() => undefined);
	return p;
}

/** Acerta o relógio local com o do servidor (resposta do envio). */
export async function receiveHlc(remote: string) {
	if (!remote) return;
	const p = chain.then(async () => {
		const c = await loadClock();
		try {
			c.recv(Date.now(), remote);
			await persist(c);
		} catch {
			/* relógio do servidor adiantado demais: ignora */
		}
	});
	chain = p.catch(() => undefined);
	await p;
}

/** Ordena pelo relógio lógico (regra do mayas-sync); devolve os mesmos objetos, na ordem. */
export async function sortOps<T extends { id: string; hlc: string }>(ops: T[]): Promise<T[]> {
	await wasmReady();
	const slim = ops.map((o) => ({ id: o.id, hlc: o.hlc, kind: 'quick_sale', payload: null }));
	const order = (JSON.parse(sort_ops_json(JSON.stringify(slim))) as { id: string }[]).map((o) => o.id);
	const by = new Map(ops.map((o) => [o.id, o]));
	return order.map((id) => by.get(id)!).filter(Boolean);
}

/** Total da venda pelo domínio do servidor. */
export async function saleTotal(lines: { gross_cents: number; discount_cents?: number; courtesy?: boolean }[], discountCents = 0) {
	await wasmReady();
	return JSON.parse(sale_totals_json(JSON.stringify(lines), discountCents)) as { total_cents: number; subtotal_cents: number; courtesy_cents: number };
}

/** O horário novo bate com algum atendimento da profissional no dia? */
export async function slotClash(busy: unknown[], start: number, duration: number, offset = 0, pause = 0): Promise<boolean> {
	await wasmReady();
	return slot_clash_json(JSON.stringify(busy), start, duration, offset, pause);
}

export async function statusCan(from: string, to: string): Promise<boolean> {
	await wasmReady();
	return status_can_change(from, to);
}
export async function statusConflict(server: string, wanted: string): Promise<string> {
	await wasmReady();
	return status_conflict_text(server, wanted);
}
