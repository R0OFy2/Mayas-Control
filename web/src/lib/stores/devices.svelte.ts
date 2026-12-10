// App Recepção (V2): agente local em 127.0.0.1:17777 com impressora térmica,
// gaveta e maquininha. Sem agente, as telas escondem esses botões.
import { get, post } from '#lib/api/client.ts';

export const AGENT = 'http://127.0.0.1:17777';

export type Paper = '58' | '80';
export type PrinterConfig =
	| { kind: 'none' }
	| { kind: 'network'; address: string; paper: Paper }
	| { kind: 'device'; path: string; paper: Paper }
	| { kind: 'memory'; paper: Paper };
export type AgentConfig = {
	printer: PrinterConfig; drawer_on_cash: boolean; print_on_bill: boolean;
	terminal: 'none' | 'simulated'; allowed_origins: string[];
};
export type AgentStatus = { version: string; printer: boolean; paper: Paper | null; terminal: string | null; config: AgentConfig };
export type CardKind = 'credit' | 'debit';
export type Charge = {
	id: string; request: { amount_cents: number; kind: CardKind; installments: number; reference: string | null };
	status: 'pending' | 'approved' | 'declined' | 'cancelled';
	message?: string; brand?: string; nsu?: string; auth_code?: string; last4?: string; reason?: string;
};

export class AgentError extends Error {}

async function call<T>(path: string, method = 'GET', body?: unknown): Promise<T> {
	let res: Response;
	try {
		res = await fetch(AGENT + path, {
			method,
			headers: body === undefined ? {} : { 'content-type': 'application/json' },
			body: body === undefined ? undefined : JSON.stringify(body),
			signal: AbortSignal.timeout(method === 'GET' && path === '/status' ? 800 : 8000)
		});
	} catch {
		throw new AgentError('O App Recepção não respondeu neste computador.');
	}
	const text = await res.text();
	const data = text ? JSON.parse(text) : null;
	if (!res.ok) throw new AgentError(data?.message ?? 'O App Recepção recusou o pedido.');
	return data as T;
}

class Devices {
	status = $state<AgentStatus | null>(null);
	checked = $state(false);

	get printer() { return !!this.status?.printer; }
	get terminal() { return !!this.status?.terminal; }

	async probe(): Promise<AgentStatus | null> {
		try {
			this.status = await call<AgentStatus>('/status');
		} catch {
			this.status = null;
		} finally {
			this.checked = true;
		}
		return this.status;
	}

	async saveConfig(c: AgentConfig) {
		await call('/config', 'PUT', c);
		await this.probe();
	}
	testPrint() { return call('/print/test', 'POST'); }
	/** Modo demonstração: texto da última impressão. */
	spool() { return call<{ count: number; last: string | null }>('/print/spool'); }

	/** Imprime o recibo da comanda faturada (dados vêm do servidor, que audita). */
	async printOrder(orderId: string, openDrawer?: boolean) {
		const job = await get<{ receipt: unknown; paid_cash: boolean }>(`/orders/${orderId}/print`);
		await call('/print/receipt', 'POST', { receipt: job.receipt, paid_cash: job.paid_cash, open_drawer: openDrawer ?? null });
	}

	/** Abre a gaveta sem venda: registra o motivo no servidor antes. */
	async openDrawer(reason: string) {
		await post('/cash/drawer', { reason });
		await call('/drawer', 'POST');
	}

	charge(amount_cents: number, kind: CardKind, installments: number, reference: string) {
		return call<Charge>('/card/charges', 'POST', { amount_cents, kind, installments, reference });
	}
	chargeStatus(id: string) { return call<Charge>(`/card/charges/${id}`); }
	cancelCharge(id: string) { return call<Charge>(`/card/charges/${id}/cancel`, 'POST'); }
}

export const devices = new Devices();
