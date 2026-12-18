/** Modal só para confirmação destrutiva (seção 3.2); `reason` pede um motivo obrigatório. */
type Pending = { title: string; text: string; ok: string; danger: boolean; ask: boolean; value: string; resolve: (v: boolean) => void };

class Dialog {
	pending = $state<Pending | null>(null);

	confirm(title: string, text = '', ok = 'Confirmar', danger = true): Promise<boolean> {
		return new Promise((resolve) => {
			this.pending = { title, text, ok, danger, ask: false, value: '', resolve };
		});
	}

	/** Confirmação com motivo. Devolve o texto digitado ou `null` se a pessoa voltar. */
	reason(title: string, text = '', ok = 'Confirmar', danger = true): Promise<string | null> {
		return new Promise((resolve) => {
			const done = (v: boolean) => resolve(v ? (this.pending?.value ?? '').trim() : null);
			this.pending = { title, text, ok, danger, ask: true, value: '', resolve: done };
		});
	}

	answer(v: boolean) {
		if (v && this.pending?.ask && !this.pending.value.trim()) return;
		this.pending?.resolve(v);
		this.pending = null;
	}
}

export const dialog = new Dialog();
