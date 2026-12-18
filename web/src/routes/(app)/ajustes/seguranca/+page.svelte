<script lang="ts">
	import { get, post, del } from '#lib/api/client.ts';
	import { dateTimeBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Field from '#lib/ui/Field.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';
	import { session } from '#lib/stores/session.svelte.ts';

	type S = { id: string; user_agent: string | null; ip: string | null; created_at: string; last_seen_at: string; current: boolean };
	let sessions = $state<S[]>([]);
	let cur = $state('');
	let next = $state('');
	const form = new FormState();
	const load = async () => (sessions = await get<S[]>('/auth/sessions'));
	$effect(() => { load(); });

	// Acesso do suporte Mayas (seção 4.5): só o dono autoriza, com prazo.
	type Grant = { id: string; granted_by_name: string | null; note: string; expires_at: string; revoked_at: string | null; created_at: string };
	let support = $state<{ grants: Grant[]; hours: number[] } | null>(null);
	let hours = $state(24);
	let note = $state('');
	$effect(() => {
		if (session.me?.is_owner) get<{ grants: Grant[]; hours: number[] }>('/support-access').then((r) => (support = r));
	});
	const activeGrant = $derived(support?.grants.find((g) => !g.revoked_at && new Date(g.expires_at) > new Date()) ?? null);
	const HOURS: Record<number, string> = { 24: '24 horas', 72: '3 dias', 168: '7 dias' };
	async function grant() {
		const r = await form.run(() => post<{ grants: Grant[]; hours: number[] }>('/support-access', { hours, note }), 'Suporte autorizado');
		if (r) { support = r; note = ''; }
	}
	async function revokeSupport() {
		const r = await form.run(() => del<{ grants: Grant[]; hours: number[] }>('/support-access'), 'Acesso do suporte retirado');
		if (r) support = r;
	}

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
		{#if support}
			<section class="card" style="padding:20px;display:grid;gap:12px" aria-labelledby="sup-t">
				<div class="hl" id="sup-t">Acesso do suporte Mayas</div>
				{#if activeGrant}
					<p class="sec">O suporte pode entrar na sua conta até <b>{dateTimeBR(activeGrant.expires_at)}</b>{activeGrant.note ? ` (${activeGrant.note})` : ''}. Cada acesso aparece na auditoria e uma faixa avisa na tela.</p>
					<div><button class="btn danger" onclick={revokeSupport} disabled={form.busy}>Retirar acesso agora</button></div>
				{:else}
					<p class="sec">Ninguém da equipe Mayas entra na sua conta sem você autorizar. Se precisar de ajuda, autorize por um prazo; dá para retirar a qualquer momento.</p>
					<div class="row-flex" style="gap:8px;flex-wrap:wrap">
						<select class="inp" style="max-width:150px" bind:value={hours} aria-label="Prazo">
							{#each support.hours as h (h)}<option value={h}>{HOURS[h] ?? `${h} h`}</option>{/each}
						</select>
						<input class="inp" style="max-width:320px" maxlength="200" placeholder="Motivo (opcional)" aria-label="Motivo" bind:value={note} />
						<button class="btn pri" onclick={grant} disabled={form.busy}>Autorizar suporte</button>
					</div>
				{/if}
				{#if support.grants.length}
					<div class="cap">Histórico: {#each support.grants.slice(0, 3) as g, i (g.id)}{i ? ' · ' : ''}{dateTimeBR(g.created_at)} por {g.granted_by_name ?? '—'}{g.revoked_at ? ' (retirado)' : ''}{/each}</div>
				{/if}
			</section>
		{/if}
	</div>
</Page>
