import type { ApptStatus } from '#lib/api/types.ts';

/** Rótulo, classe do protótipo e cor padrão de cada status. */
export const STATUS: Record<ApptStatus, { label: string; cls: string; color: string }> = {
	unconfirmed: { label: 'Não confirmado', cls: 'st-nc', color: 'var(--st-nc)' },
	confirmed: { label: 'Confirmado', cls: 'st-conf', color: 'var(--st-conf)' },
	waiting: { label: 'Aguardando', cls: 'st-agu', color: 'var(--st-agu)' },
	in_service: { label: 'Em atendimento', cls: 'st-at', color: 'var(--st-at)' },
	billed: { label: 'Faturado', cls: 'st-fat', color: 'var(--st-fat)' },
	cancelled: { label: 'Cancelado', cls: 'st-canc', color: 'var(--st-canc)' },
	no_show: { label: 'Faltou', cls: 'st-falta', color: 'var(--st-canc)' }
};

/** Status que o usuário escolhe no inspetor (faturado vem da comanda). */
export const SETTABLE: ApptStatus[] = ['unconfirmed', 'confirmed', 'waiting', 'in_service', 'cancelled', 'no_show'];

export const isClosed = (s: ApptStatus) => s === 'billed' || s === 'cancelled' || s === 'no_show';
export const isOff = (s: ApptStatus) => s === 'cancelled' || s === 'no_show';

/** Cor do status: personalizada nas configurações ou a do sistema. */
export const statusColor = (s: ApptStatus, custom: Record<string, string> | undefined) => custom?.[s] || STATUS[s].color;

export const ORIGIN: Record<string, string> = {
	reception: 'Recepção',
	online: 'Agendamento online',
	whatsapp: 'WhatsApp',
	phone: 'Telefone',
	waitlist: 'Lista de espera',
	recurrence: 'Recorrência',
	google: 'Google',
	instagram: 'Instagram'
};

export const PERIOD: Record<string, string> = { any: 'Qualquer horário', morning: 'Manhã', afternoon: 'Tarde', evening: 'Noite' };

const WEEK = ['domingo', 'segunda', 'terça', 'quarta', 'quinta', 'sexta', 'sábado'];
const MONTHS = ['janeiro', 'fevereiro', 'março', 'abril', 'maio', 'junho', 'julho', 'agosto', 'setembro', 'outubro', 'novembro', 'dezembro'];

/** Datas como AAAA-MM-DD, sem fuso (calendário do salão). */
export function parseDay(iso: string): Date {
	const [y, m, d] = iso.split('-').map(Number);
	return new Date(Date.UTC(y!, m! - 1, d!));
}
export function fmtDay(d: Date): string {
	return d.toISOString().slice(0, 10);
}
export function addDays(iso: string, n: number): string {
	const d = parseDay(iso);
	d.setUTCDate(d.getUTCDate() + n);
	return fmtDay(d);
}
export function addMonths(iso: string, n: number): string {
	const d = parseDay(iso);
	const day = d.getUTCDate();
	d.setUTCDate(1);
	d.setUTCMonth(d.getUTCMonth() + n);
	const last = new Date(Date.UTC(d.getUTCFullYear(), d.getUTCMonth() + 1, 0)).getUTCDate();
	d.setUTCDate(Math.min(day, last));
	return fmtDay(d);
}
export const weekday = (iso: string) => parseDay(iso).getUTCDay();
/** Segunda-feira da semana do dia. */
export const weekStart = (iso: string) => addDays(iso, -((weekday(iso) + 6) % 7));
export const monthStart = (iso: string) => iso.slice(0, 8) + '01';
export function longDay(iso: string): string {
	const d = parseDay(iso);
	const w = WEEK[d.getUTCDay()]!;
	return `${w[0]!.toUpperCase()}${w.slice(1)}${d.getUTCDay() === 0 || d.getUTCDay() === 6 ? '' : '-feira'}, ${d.getUTCDate()} de ${MONTHS[d.getUTCMonth()]}`;
}
export const shortDay = (iso: string) => {
	const d = parseDay(iso);
	return `${WEEK[d.getUTCDay()]!.slice(0, 3)} ${d.getUTCDate()}`;
};
export const monthName = (iso: string) => {
	const d = parseDay(iso);
	return `${MONTHS[d.getUTCMonth()]} de ${d.getUTCFullYear()}`;
};
export const ddmm = (iso: string) => `${iso.slice(8, 10)}/${iso.slice(5, 7)}`;

/** Distribui eventos sobrepostos em faixas lado a lado (como no protótipo). */
export function lanes<T extends { start_min: number; duration_min: number }>(list: T[]): Map<T, { lane: number; of: number }> {
	const out = new Map<T, { lane: number; of: number }>();
	const sorted = [...list].sort((a, b) => a.start_min - b.start_min);
	let group: T[] = [];
	let end = -1;
	const flush = () => {
		const ends: number[] = [];
		for (const a of group) {
			let i = ends.findIndex((e) => e <= a.start_min);
			if (i < 0) {
				i = ends.length;
				ends.push(0);
			}
			ends[i] = a.start_min + a.duration_min;
			out.set(a, { lane: i, of: 0 });
		}
		for (const a of group) out.get(a)!.of = ends.length;
		group = [];
	};
	for (const a of sorted) {
		if (a.start_min >= end) flush();
		group.push(a);
		end = Math.max(end, a.start_min + a.duration_min);
	}
	flush();
	return out;
}
