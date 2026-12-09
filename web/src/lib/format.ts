/** Formatação pt-BR: dinheiro em centavos, datas no fuso do salão. */

const brlFmt = new Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'BRL' });
export const brl = (cents: number | null | undefined) => brlFmt.format((cents ?? 0) / 100);

/** "12,50" | "12.50" | "R$ 1.234,56" -> centavos. */
export function parseMoney(s: string): number | null {
	const t = s.replace(/[^\d,.-]/g, '');
	if (!t) return null;
	const norm = t.includes(',') ? t.replace(/\./g, '').replace(',', '.') : t;
	const v = Number(norm);
	return Number.isFinite(v) ? Math.round(v * 100) : null;
}
export const moneyInput = (cents: number | null | undefined) =>
	cents == null ? '' : (cents / 100).toFixed(2).replace('.', ',');

export const pct = (bp: number) => `${(bp / 100).toLocaleString('pt-BR', { maximumFractionDigits: 2 })}%`;

export const hm = (min: number) =>
	`${String(Math.floor(min / 60)).padStart(2, '0')}:${String(min % 60).padStart(2, '0')}`;
export function parseHm(s: string): number | null {
	const m = /^(\d{1,2}):(\d{2})$/.exec(s.trim());
	if (!m) return null;
	const v = Number(m[1]) * 60 + Number(m[2]);
	return v >= 0 && v <= 1440 ? v : null;
}

export const dateBR = (iso: string | null | undefined) =>
	iso ? new Date(iso.length === 10 ? iso + 'T12:00:00' : iso).toLocaleDateString('pt-BR') : '';
export const dateTimeBR = (iso: string | null | undefined) =>
	iso ? new Date(iso).toLocaleString('pt-BR', { dateStyle: 'short', timeStyle: 'short' }) : '';
export const timeBR = (iso: string) =>
	new Date(iso).toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' });

export function initials(name: string): string {
	return name.split(/\s+/).filter(Boolean).map((w) => w[0]).slice(0, 2).join('').toUpperCase();
}

export function phoneBR(e164: string | null | undefined): string {
	if (!e164) return '';
	const d = e164.replace(/\D/g, '').replace(/^55/, '');
	if (d.length === 11) return `(${d.slice(0, 2)}) ${d.slice(2, 7)}-${d.slice(7)}`;
	if (d.length === 10) return `(${d.slice(0, 2)}) ${d.slice(2, 6)}-${d.slice(6)}`;
	return e164;
}

/** AAAA-MM-DD local. */
export function isoDate(d: Date): string {
	return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

export function downloadCsv(name: string, rows: (string | number | null | undefined)[][]) {
	const esc = (v: string | number | null | undefined) => {
		const s = v == null ? '' : String(v);
		return /[";\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
	};
	// Separador ";" e BOM para o Excel em português abrir certo.
	const csv = '﻿' + rows.map((r) => r.map(esc).join(';')).join('\n');
	const a = document.createElement('a');
	a.href = URL.createObjectURL(new Blob([csv], { type: 'text/csv;charset=utf-8' }));
	a.download = name;
	a.click();
	URL.revokeObjectURL(a.href);
}

/** Quantidade em milésimos -> "30", "30,5" (até 3 casas). */
export const qty = (milli: number | null | undefined) =>
	((milli ?? 0) / 1000).toLocaleString('pt-BR', { maximumFractionDigits: 3 });

/** "30,5" -> 30500. */
export function parseQty(s: string): number | null {
	const raw = s.trim();
	if (!raw) return null;
	const t = raw.includes(',') ? raw.replace(/\./g, '').replace(',', '.') : raw;
	const n = Number(t);
	return Number.isFinite(n) && n >= 0 ? Math.round(n * 1000) : null;
}

/** Minutos -> "1h30", "45 min". */
export const duration = (min: number) => {
	const h = Math.floor(min / 60), m = min % 60;
	return h ? `${h}h${m ? String(m).padStart(2, '0') : ''}` : `${m} min`;
};

/** Quantidade na unidade de consumo: "1,5 kg", "250 ml", "3 un". */
export function measureQty(milli: number, measure: string): string {
	const big = Math.abs(milli) >= 1_000_000;
	if (measure === 'g' && big) return `${qty(milli / 1000)} kg`;
	if (measure === 'ml' && big) return `${qty(milli / 1000)} l`;
	return `${qty(milli)} ${measure}`;
}
