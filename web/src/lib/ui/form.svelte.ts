import { ApiError } from '#lib/api/client.ts';
import { toasts } from '#lib/stores/toast.svelte.ts';

/** Estado de envio de formulário com erro por campo vindo da API. */
export class FormState {
	busy = $state(false);
	errors = $state<Record<string, string>>({});
	message = $state('');

	async run<T>(fn: () => Promise<T>, success?: string): Promise<T | undefined> {
		this.busy = true;
		this.errors = {};
		this.message = '';
		try {
			const r = await fn();
			if (success) toasts.show(success);
			return r;
		} catch (e) {
			if (e instanceof ApiError && e.field) this.errors = { [e.field]: e.message };
			else if (e instanceof ApiError) {
				this.message = e.message;
				toasts.error(e);
			} else {
				this.message = 'Não foi possível concluir. Verifique a conexão.';
				toasts.error(this.message);
			}
			return undefined;
		} finally {
			this.busy = false;
		}
	}
}
