// Exportar relatório: registra na auditoria (pede a permissão "Exportar
// relatórios") e baixa o CSV com o que está na tela.
import { post } from '#lib/api/client.ts';
import { downloadCsv } from '#lib/format.ts';
import { toasts } from '#lib/stores/toast.svelte.ts';

export async function exportCsv(report: string, file: string, rows: (string | number | null | undefined)[][], filters: Record<string, unknown> = {}) {
	try {
		await post('/reports/export', { report, rows: Math.max(rows.length - 1, 0), filters });
		downloadCsv(file, rows);
	} catch (x) {
		toasts.error(x);
	}
}
export const cents = (c: number) => (c / 100).toFixed(2).replace('.', ',');
