<script lang="ts">
	import { get, post, del } from '#lib/api/client.ts';
	import { dateTimeBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Field from '#lib/ui/Field.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	type S = { id: string; user_agent: string | null; ip: string | null; created_at: string; last_seen_at: string; current: boolean };
	let sessions = $state<S[]>([]);
	let cur = $state('');
	let next = $state('');
	const form = new FormState();
	const load = async () => (sessions = await get<S[]>('/auth/sessions'));
	$effect(() => { load(); });

	async function change(e: Event) {
		e.preventDefault();
		const r = await form.run(() => post('/auth/password', { current_password: cur, new_password: next }), 'Senha trocada. Os outros aparelhos foram desconectados.');
		if (r !== undefined || !Object.keys(form.errors).length) { cur = ''; next = ''; await load(); }
	}
	async function revoke(s: S) {
		await form.run(() => del(`/auth/sessions/${s.id}`), 'Aparelho desconectado');
		await load();
	}
	function device(ua: string | null) {
		if (!ua) return 'Aparelho desconhecido';
		const os = /Windows/.test(ua) ? 'Windows' : /Mac OS/.test(ua) ? 'macOS' : /Android/.test(ua) ? 'Android' : /iPhone|iPad/.test(ua) ? 'iOS' : /Linux/.test(ua) ? 'Linux' : '';
		const br = /Edg\//.test(ua) ? 'Edge' : /Chrome\//.test(ua) ? 'Chrome' : /Firefox\//.test(ua) ? 'Firefox' : /Safari\//.test(ua) ? 'Safari' : 'Navegador';
		return `${br}${os ? ' no ' + os : ''}`;
	}
</script>

<Page title="Senha e aparelhos">
	<div class="settings-list">
		<form class="card" style="padding:20px;display:grid;gap:14px" onsubmit={change}>
			<div class="hl">Trocar senha</div>
			<Field label="Senha atual" id="s_cur" error={form.errors.current_password}><input class="inp" id="s_cur" type="password" autocomplete="current-password" required bind:value={cur} /></Field>
			<Field label="Nova senha" id="s_new" error={form.errors.new_password} help="Pelo menos 8 caracteres."><input class="inp" id="s_new" type="password" autocomplete="new-password" required bind:value={next} /></Field>
			<div><button class="btn pri" disabled={form.busy}>Trocar senha</button></div>
		</form>
		<div>
			<div class="lh">Aparelhos conectados</div>
			<div class="list card">
				{#each sessions as s (s.id)}
					<div class="li">
						<div class="grow">{device(s.user_agent)}{#if s.current} <span class="pill">Este aparelho</span>{/if}<small>Visto em {dateTimeBR(s.last_seen_at)}{s.ip ? ' · ' + s.ip : ''}</small></div>
						{#if !s.current}<button class="btn danger" onclick={() => revoke(s)}>Desconectar</button>{/if}
					</div>
				{/each}
			</div>
		</div>
	</div>
</Page>
