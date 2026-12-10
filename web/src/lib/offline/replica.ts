// Cópia local do dia da recepção (seção 4.3): agenda de hoje e dos próximos 7
// dias, clientes, serviços, preços e caixa aberto, no SQLite do aparelho.
// Atualiza sozinha com a internet; sem ela, as telas leem daqui.
import { get, setOfflineReader } from '#lib/api/client.ts';
import type { AgendaItem, AgendaBlock, AgendaView, Client } from '#lib/api/types.ts';
import { localdb, lit } from './localdb.ts';

const DAYS = 7;
const SNAPS = ['/catalog/services', '/team/professionals', '/stock/positions?only=sale', '/finance/payment-methods', '/cash/current', '/catalog/resources', '/finance/accounts'];
const unit = () => (typeof localStorage === 'undefined' ? '' : (localStorage.getItem('unit') ?? ''));

const addDays = (iso: string, n: number) => {
	const d = new Date(iso + 'T12:00:00');
	d.setDate(d.getDate() + n);
	return d.toISOString().slice(0, 10);
};

let busy = false;
let started = false;

/** Baixa a cópia do dia. Silencioso em caso de falha: a anterior continua valendo. */
export async function refresh(): Promise<boolean> {
	if (busy || !navigator.onLine || !(await localdb.ready())) return false;
	busy = true;
	try {
		const first = await get<AgendaView>('/agenda');
		const from = first.today;
		const to = addDays(from, DAYS);
		const v = await get<AgendaView>(`/agenda?from=${from}&to=${to}`);
		const stmts: string[] = [
			`DELETE FROM agenda_items`, `DELETE FROM agenda_blocks`, `DELETE FROM clients`,
			`DELETE FROM snap WHERE k LIKE '/agenda/appointments/%'`
		];
		for (const i of v.items) stmts.push(`INSERT INTO agenda_items (id, day, json) VALUES (${lit(i.id)}, ${lit(i.day)}, ${lit(JSON.stringify(i))})`);
		for (const b of v.blocks) stmts.push(`INSERT INTO agenda_blocks (id, day, json) VALUES (${lit(b.id)}, ${lit(b.day)}, ${lit(JSON.stringify(b))})`);
		const meta = { professionals: v.professionals, settings: v.settings, today: v.today, from, to, at: Date.now() };
		stmts.push(`INSERT INTO snap (k, body, at) VALUES ('agenda_meta', ${lit(JSON.stringify(meta))}, ${Date.now()}) ON CONFLICT(k) DO UPDATE SET body = excluded.body, at = excluded.at`);
		stmts.push(`INSERT INTO meta (k, v) VALUES ('replica_unit', ${lit(unit())}) ON CONFLICT(k) DO UPDATE SET v = excluded.v`);
		for (const p of SNAPS) {
			const body = await get<unknown>(p).catch(() => undefined);
			if (body !== undefined) stmts.push(`INSERT INTO snap (k, body, at) VALUES (${lit(p)}, ${lit(JSON.stringify(body))}, ${Date.now()}) ON CONFLICT(k) DO UPDATE SET body = excluded.body, at = excluded.at`);
		}
		const clients = await get<Client[]>('/clients?limit=200').catch(() => [] as Client[]);
		for (const c of clients) stmts.push(`INSERT INTO clients (id, name, phone, json) VALUES (${lit(c.id)}, ${lit(c.full_name)}, ${lit(c.phone)}, ${lit(JSON.stringify(c))})`);
		// Detalhe de hoje e amanhã, para abrir o atendimento sem internet.
		const soon = [...new Set(v.items.filter((i) => i.day <= addDays(from, 1)).map((i) => i.appointment_id))].slice(0, 40);
		for (const id of soon) {
			const d = await get<unknown>(`/agenda/appointments/${id}`).catch(() => undefined);
			if (d !== undefined) stmts.push(`INSERT INTO snap (k, body, at) VALUES (${lit(`/agenda/appointments/${id}`)}, ${lit(JSON.stringify(d))}, ${Date.now()}) ON CONFLICT(k) DO UPDATE SET body = excluded.body, at = excluded.at`);
		}
		await localdb.batch(stmts);
		return true;
	} catch {
		return false;
	} finally {
		busy = false;
	}
}

/** Quando foi a última cópia (ms) ou null. */
export async function lastRefresh(): Promise<number | null> {
	if (!(await localdb.ready())) return null;
	const r = await localdb.query<{ at: number }>("SELECT at FROM snap WHERE k = 'agenda_meta'").catch(() => []);
	return r[0]?.at ?? null;
}

type Meta = { professionals: AgendaView['professionals']; settings: AgendaView['settings']; today: string; from: string; to: string };

/** Lê uma tela da cópia local. `undefined` = não há cópia para este pedido. */
export async function read(path: string): Promise<unknown> {
	if (!(await localdb.ready())) return undefined;
	const [route = '', query = ''] = path.split('?');
	const q = new URLSearchParams(query);
	const savedUnit = (await localdb.query<{ v: string }>("SELECT v FROM meta WHERE k = 'replica_unit'").catch(() => []))[0]?.v ?? '';
	if (savedUnit !== unit()) return undefined;
	if (route === '/agenda') {
		const m = (await localdb.query<{ body: string }>("SELECT body FROM snap WHERE k = 'agenda_meta'").catch(() => []))[0];
		if (!m) return undefined;
		const meta = JSON.parse(m.body) as Meta;
		const f = q.get('from') ?? meta.today;
		const t = q.get('to') ?? f;
		if (f < meta.from || t > meta.to) return undefined;
		const rows = await localdb.query<{ json: string }>('SELECT json FROM agenda_items WHERE day BETWEEN ? AND ? ORDER BY day', [f, t]);
		const blocks = await localdb.query<{ json: string }>('SELECT json FROM agenda_blocks WHERE day BETWEEN ? AND ?', [f, t]);
		let items = rows.map((r) => JSON.parse(r.json) as AgendaItem);
		const only = q.get('professional_id');
		if (only) items = items.filter((i) => i.professional_id === only);
		const now = new Date();
		return {
			items,
			blocks: blocks.map((r) => JSON.parse(r.json) as AgendaBlock),
			professionals: meta.professionals
				.filter((p) => !only || p.id === only)
				.map((p) => ({ ...p, days: p.days.filter((d) => d.day >= f && d.day <= t) })),
			settings: meta.settings, today: meta.today, now_min: now.getHours() * 60 + now.getMinutes(), risk: []
		} satisfies AgendaView;
	}
	if (route === '/clients' && (q.has('q') || q.has('limit'))) {
		const term = (q.get('q') ?? '').trim().toLowerCase();
		const digits = term.replace(/\D/g, '');
		const lim = Number(q.get('limit') ?? 20);
		const rows = await localdb.query<{ json: string; name: string; phone: string | null }>('SELECT json, name, phone FROM clients ORDER BY name');
		const out = rows.filter((r) => !term || r.name.toLowerCase().includes(term) || (digits.length >= 3 && (r.phone ?? '').replace(/\D/g, '').includes(digits)));
		return out.slice(0, lim).map((r) => JSON.parse(r.json));
	}
	const snap = async (k: string) => (await localdb.query<{ body: string }>('SELECT body FROM snap WHERE k = ?', [k]).catch(() => []))[0];
	const hit = (await snap(path)) ?? (query ? await snap(route) : undefined);
	return hit ? JSON.parse(hit.body) : undefined;
}

/** Liga a cópia local: atualiza com a internet e responde às leituras sem ela. */
export function start() {
	if (started || typeof window === 'undefined') return;
	started = true;
	setOfflineReader(read);
	const go = () => { setTimeout(refresh, 1500); };
	go();
	addEventListener('online', go);
	setInterval(() => { if (document.visibilityState === 'visible') refresh(); }, 10 * 60 * 1000);
	addEventListener('mayas:synced', go);
}

/** Atendimentos da profissional no dia, da cópia local (para checar choque sem internet). */
export async function busyOf(professionalId: string, day: string): Promise<AgendaItem[]> {
	if (!(await localdb.ready())) return [];
	const rows = await localdb.query<{ json: string }>('SELECT json FROM agenda_items WHERE day = ?', [day]).catch(() => []);
	return rows.map((r) => JSON.parse(r.json) as AgendaItem).filter((i) => i.professional_id === professionalId);
}
