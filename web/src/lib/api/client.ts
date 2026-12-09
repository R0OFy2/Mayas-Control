/** Cliente mínimo da API. Os tipos virão gerados do OpenAPI (utoipa). */

export type Health = { status: 'ok'; version: string };

export class ApiError extends Error {
	constructor(
		public readonly status: number,
		public readonly code: string,
		message: string
	) {
		super(message);
	}
}

export async function api<T>(path: string, init?: RequestInit): Promise<T> {
	const res = await fetch(`/api${path}`, {
		...init,
		credentials: 'same-origin',
		headers: { accept: 'application/json', ...init?.headers }
	});
	if (!res.ok) {
		let code = 'http_error';
		let message = res.statusText;
		try {
			const body = (await res.json()) as { error?: string; message?: string };
			code = body.error ?? code;
			message = body.message ?? message;
		} catch {
			// corpo não-JSON
		}
		throw new ApiError(res.status, code, message);
	}
	return (await res.json()) as T;
}
