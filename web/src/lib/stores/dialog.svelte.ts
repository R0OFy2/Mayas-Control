/** Modal só para confirmação destrutiva (seção 3.2). */
type Pending = { title: string; text: string; ok: string; danger: boolean; resolve: (v: boolean) => void };

class Dialog {
	pending = $state<Pending | null>(null);

	confirm(title: string, text = '', ok = 'Confirmar', danger = true): Promise<boolean> {
		return new Promise((resolve) => {
			this.pending = { title, text, ok, danger, resolve };
		});
	}

	answer(v: boolean) {
		this.pending?.resolve(v);
		this.pending = null;
	}
}

export const dialog = new Dialog();
