// Carrega um relatório pelo período e descarta respostas atrasadas.
import { get, qs } from '#lib/api/client.ts';
import type { RPeriod } from '#lib/api/types.ts';

export class ReportLoader<T extends { period: RPeriod }> {
	data = $state<T | null>(null);
	failed = $state(false);
	#seq = 0;
	constructor(private path: string, private onperiod: (today: string) => void) {}
	async load(from: string, to: string) {
		const n = ++this.#seq;
		try {
			const x = await get<T>(`${this.path}${qs({ from: from || null, to: to || null })}`);
			if (n !== this.#seq) return;
			this.data = x;
			this.failed = false;
			this.onperiod(x.period.today);
		} catch {
			if (n === this.#seq) this.failed = true;
		}
	}
}
