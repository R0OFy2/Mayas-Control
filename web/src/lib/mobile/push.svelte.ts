// Aparelho que recebe os avisos da profissional. No app (Tauri mobile) o shell
// nativo entrega o token do FCM/APNs em `window.__MAYAS_PUSH__`; no navegador
// usamos um código do aparelho, que o servidor simulado aceita.
import { del, get, post } from '#lib/api/client.ts';

export type Device = { id: string; platform: string; label: string; last_seen_at: string; created_at: string };
export type DeviceList = { devices: Device[]; simulated: boolean };
type Native = { platform: 'android' | 'ios'; token: string; label?: string };

const native = (): Native | null => (typeof window === 'undefined' ? null : ((window as unknown as { __MAYAS_PUSH__?: Native }).__MAYAS_PUSH__ ?? null));

function localToken(): string {
	let t = localStorage.getItem('push_token');
	if (!t) {
		t = `web-${crypto.randomUUID()}`;
		localStorage.setItem('push_token', t);
	}
	return t;
}

class PushDevices {
	list = $state<Device[]>([]);
	simulated = $state(true);
	loaded = $state(false);
	/** Id do cadastro deste aparelho, se estiver ativo. */
	mine = $state<string | null>(null);

	get isNative() { return native() !== null; }

	async load() {
		const r = await get<DeviceList>('/me/push-devices');
		this.list = r.devices;
		this.simulated = r.simulated;
		this.loaded = true;
		const token = native()?.token ?? localStorage.getItem('push_token');
		this.mine = token && localStorage.getItem('push_device') && r.devices.some((d) => d.id === localStorage.getItem('push_device')) ? localStorage.getItem('push_device') : null;
	}

	async enable() {
		const n = native();
		const body = n
			? { platform: n.platform, token: n.token, label: n.label ?? 'Celular' }
			: { platform: 'web', token: localToken(), label: navigator.platform ? `Navegador (${navigator.platform})` : 'Navegador' };
		const d = await post<Device>('/me/push-devices', body);
		localStorage.setItem('push_device', d.id);
		await this.load();
	}

	async disable(id: string) {
		await del(`/me/push-devices/${id}`);
		if (localStorage.getItem('push_device') === id) localStorage.removeItem('push_device');
		await this.load();
	}
}

export const pushDevices = new PushDevices();
