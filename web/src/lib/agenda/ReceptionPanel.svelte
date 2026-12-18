<script lang="ts">
	// Tela da recepção (AG-16) e QR de check-in (AG-14): gera o link secreto
	// para abrir na TV ou no tablet da recepção.
	import { del, get, post } from '#lib/api/client.ts';
	import { dateBR } from '#lib/format.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { FormState } from '#lib/ui/form.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';

	type Info = { active: boolean; created_at: string | null; expires_at: string | null; url: string | null };
	let info = $state<Info | null>(null);
	let fresh = $state('');
	let copied = $state(false);
	const form = new FormState();
	const canEdit = session.can('settings', 'edit');

	$effect(() => { get<Info>('/agenda/reception').then((r) => (info = r)).catch(() => {}); });

	async function create() {
		if (info?.active && !(await dialog.confirm('Gerar um link novo?', 'A tela que estiver aberta com o link atual para de funcionar, e o QR de check-in impresso também muda.', 'Gerar novo', false))) return;
		const r = await form.run(() => post<Info>('/agenda/reception'), 'Link da recepção criado');
		if (r) { info = r; fresh = location.origin + (r.url ?? ''); }
	}
	async function revoke() {
		if (!(await dialog.confirm('Desligar a tela da recepção?', 'O link e o QR de check-in param de funcionar na hora.', 'Desligar'))) return;
		const r = await form.run(() => del<Info>('/agenda/reception'), 'Tela da recepção desligada');
		if (r) { info = r; fresh = ''; }
	}
	async function copy() {
		try { await navigator.clipboard.writeText(fresh); copied = true; setTimeout(() => (copied = false), 2000); } catch { /* fica visível para copiar à mão */ }
	}
</script>

<div style="display:grid;gap:16px">
	<p class="sec" style="margin:0">
		Abra este link na TV ou no tablet da recepção. A tela mostra a fila do dia (atrasados, aguardando, em atendimento e próximos) com o
		primeiro nome da cliente, e um QR para ela fazer check-in pelo celular. A profissional recebe o aviso “Cliente chegou” na hora.
	</p>
	{#if fresh}
		<div class="card" style="padding:14px;display:grid;gap:8px">
			<b>Link da tela</b>
			<input class="inp" readonly value={fresh} onfocus={(e) => e.currentTarget.select()} aria-label="Link da tela da recepção" />
			<div class="row-flex" style="gap:8px">
				<button class="btn" onclick={copy}><Icon name="copy" />{copied ? 'Copiado' : 'Copiar'}</button>
				<a class="btn pri" href={fresh} target="_blank" rel="noopener"><Icon name="tv" />Abrir a tela</a>
			</div>
			<p class="cap" style="margin:0">Guarde agora: por segurança, o link só aparece uma vez. Se perder, gere outro.</p>
		</div>
	{:else if info?.active}
		<div class="banner" role="status" style="border:0;border-radius:10px"><Icon name="tv" />Tela ligada desde {info.created_at ? dateBR(info.created_at) : ''}. Vale até {info.expires_at ? dateBR(info.expires_at) : ''}.</div>
	{:else if info}
		<div class="banner" role="status" style="border:0;border-radius:10px">A tela da recepção está desligada.</div>
	{/if}
	{#if canEdit}
		<div class="row-flex" style="gap:8px;flex-wrap:wrap">
			<button class="btn {info?.active ? '' : 'pri'}" onclick={create} disabled={form.busy}><Icon name="qr" />{info?.active ? 'Gerar link novo' : 'Ligar a tela da recepção'}</button>
			{#if info?.active}<button class="btn danger" onclick={revoke} disabled={form.busy}>Desligar</button>{/if}
		</div>
	{:else}
		<p class="cap">Só quem pode mexer nas configurações liga ou troca a tela.</p>
	{/if}
	<div class="sec" style="font-size:13px">
		<b>Na hora da chegada:</b> a cliente lê o QR e digita o celular do cadastro. O agendamento de hoje vira “Aguardando”. Se ela preferir
		falar com a recepção, mude o status para Aguardando na agenda: a profissional é avisada do mesmo jeito.
	</div>
</div>
