// Atalhos de período dos relatórios (datas do salão, AAAA-MM-DD).
import { addDays, addMonths, monthStart, ddmm } from '#lib/agenda/status.ts';

export type Preset = 'hoje' | '7d' | 'mes' | 'mes_passado' | '30d' | 'ano' | 'custom';
export const PRESETS: [Preset, string][] = [['hoje', 'Hoje'], ['7d', '7 dias'], ['mes', 'Este mês'], ['mes_passado', 'Mês passado'], ['30d', '30 dias'], ['ano', 'Este ano'], ['custom', 'Personalizado']];

export function range(p: Preset, today: string): { from: string; to: string } {
	switch (p) {
		case 'hoje':
			return { from: today, to: today };
		case '7d':
			return { from: addDays(today, -6), to: today };
		case '30d':
			return { from: addDays(today, -29), to: today };
		case 'mes_passado': {
			const s = addMonths(monthStart(today), -1);
			return { from: s, to: addDays(monthStart(today), -1) };
		}
		case 'ano':
			return { from: today.slice(0, 4) + '-01-01', to: today };
		default:
			return { from: monthStart(today), to: today };
	}
}

export const label = (from: string, to: string) => (from === to ? ddmm(from) : `${ddmm(from)} a ${ddmm(to)}`);

/** Variação em pontos-base -> "+12%" / "−5%". */
export function delta(bp: number | null): string {
	if (bp === null) return '';
	const v = Math.round(bp / 100);
	return `${v > 0 ? '+' : v < 0 ? '−' : ''}${Math.abs(v).toLocaleString('pt-BR')}%`;
}
