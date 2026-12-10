/// <reference lib="webworker" />
// Banco SQLite local do aparelho (seção 4.3): SQLite em WebAssembly gravado no
// armazenamento privado do navegador (OPFS). Roda num worker para não travar a
// tela. Guarda o log de operações, o relógio lógico e a cópia do dia da
// recepção (agenda dos próximos 7 dias, clientes, serviços, preços e caixa).
import sqlite3InitModule from '@sqlite.org/sqlite-wasm';

type Req = { id: number; sql: string; bind?: unknown[]; many?: string[] };
type Res = { id: number; rows?: Record<string, unknown>[]; error?: string };

const SCHEMA = `
CREATE TABLE IF NOT EXISTS ops (id TEXT PRIMARY KEY, hlc TEXT NOT NULL, state TEXT NOT NULL, json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS snap (k TEXT PRIMARY KEY, body TEXT NOT NULL, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS agenda_items (id TEXT PRIMARY KEY, day TEXT NOT NULL, json TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS agenda_items_day ON agenda_items (day);
CREATE TABLE IF NOT EXISTS agenda_blocks (id TEXT PRIMARY KEY, day TEXT NOT NULL, json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS clients (id TEXT PRIMARY KEY, name TEXT NOT NULL, phone TEXT, json TEXT NOT NULL);
`;

type Db = { exec(o: unknown): unknown; close(): void };
let db: Db | null = null;
let persistent = false;
let starting: Promise<void> | null = null;

async function start() {
	const sqlite3 = await sqlite3InitModule();
	try {
		const pool = await sqlite3.installOpfsSAHPoolVfs({ name: 'mayas-opfs', initialCapacity: 6 });
		db = new pool.OpfsSAHPoolDb('/mayas.db') as unknown as Db;
		persistent = true;
	} catch {
		// Sem OPFS (navegação privada, outra aba com o banco aberto): quem chama usa o plano B.
		db = null;
		throw new Error('opfs-indisponivel');
	}
	db.exec('PRAGMA journal_mode=DELETE; PRAGMA synchronous=NORMAL;');
	db.exec(SCHEMA);
}

self.onmessage = async (e: MessageEvent<Req>) => {
	const { id, sql, bind, many } = e.data;
	const reply = (r: Omit<Res, 'id'>) => (self as unknown as Worker).postMessage({ id, ...r } satisfies Res);
	try {
		starting ??= start();
		await starting;
		if (!db) throw new Error('sem-banco');
		if (sql === '__persistent__') return reply({ rows: [{ persistent }] });
		if (many) {
			db.exec('BEGIN');
			try {
				for (const s of many) db.exec(s);
				db.exec('COMMIT');
			} catch (err) {
				db.exec('ROLLBACK');
				throw err;
			}
			return reply({ rows: [] });
		}
		const rows = db.exec({ sql, bind: bind ?? [], rowMode: 'object', returnValue: 'resultRows' }) as Record<string, unknown>[];
		reply({ rows: rows ?? [] });
	} catch (err) {
		reply({ error: err instanceof Error ? err.message : String(err) });
	}
};
