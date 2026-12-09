/** Toasts no canto inferior, empilháveis, com desfazer (seção 3.4). */

export type Toast = { id: number; text: string; undo?: () => void | Promise<void>; kind?: 'err' };

class Toasts {
	list = $state<Toast[]>([]);
	#n = 0;

	show(text: string, undo?: Toast['undo'], ms = 5000) {
		const id = ++this.#n;
		this.list.push({ id, text, undo });
		setTimeout(() => this.dismiss(id), ms);
	}

	error(e: unknown) {
		const text = e instanceof Error ? e.message : String(e);
		const id = ++this.#n;
		this.list.push({ id, text, kind: 'err' });
		setTimeout(() => this.dismiss(id), 7000);
	}

	dismiss(id: number) {
		this.list = this.list.filter((t) => t.id !== id);
	}
}

export const toasts = new Toasts();
