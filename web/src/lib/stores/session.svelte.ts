import { get, put } from '#lib/api/client.ts';
import type { Action, Me, Module, Preferences } from '#lib/api/types.ts';

class Session {
	me = $state<Me | null>(null);
	loading = $state(true);

	async load(): Promise<Me | null> {
		this.loading = true;
		try {
			this.me = await get<Me>('/auth/me');
			applyPreferences(this.me.user.preferences);
		} catch {
			this.me = null;
		} finally {
			this.loading = false;
		}
		return this.me;
	}

	set(me: Me) {
		this.me = me;
		applyPreferences(me.user.preferences);
	}

	can(module: Module, action: Action = 'access'): boolean {
		const m = this.me?.permissions[module];
		return !!m && m.includes('access') && m.includes(action);
	}

	/** Recurso liberado por feature flag. */
	has(feature: string): boolean {
		return this.me?.features.includes(feature) ?? false;
	}

	get readOnly(): boolean {
		const s = this.me?.tenant.status;
		return s === 'read_only' || s === 'cancelled';
	}

	async savePreferences(p: Preferences) {
		if (this.me) this.me.user.preferences = p;
		applyPreferences(p);
		await put('/me/preferences', p);
	}
}

export const session = new Session();

export function applyPreferences(p: Preferences) {
	const root = document.documentElement;
	const dark =
		p.theme === 'dark' || (p.theme === 'auto' && matchMedia('(prefers-color-scheme: dark)').matches);
	root.dataset.mode = dark ? 'dark' : 'light';
	root.dataset.dens = p.density === 'compact' ? 'compacto' : 'confortavel';
	root.classList.toggle('leve', p.light_mode);
}
