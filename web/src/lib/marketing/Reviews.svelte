<script lang="ts">
	// Avaliações e NPS (MK-09): notas por profissional, tarefa para nota baixa
	// e o que aparece na página do salão.
	import { page } from '$app/state';
	import { ApiError, get, put, qs } from '#lib/api/client.ts';
	import type { Review, ReviewList } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dateTimeBR } from '#lib/format.ts';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Field from '#lib/ui/Field.svelte';

	const canEdit = $derived(session.can('marketing', 'edit'));
	let data = $state<ReviewList | null>(null);
	let failed = $state(false);
	let only = $state<'' | 'open'>('');
	async function load() {
		try {
			data = await get<ReviewList>(`/reviews${qs({ open: only === 'open' ? 'true' : null })}`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void only;
		load();
	});
	const avg = (x10: number) => (x10 / 10).toLocaleString('pt-BR', { minimumFractionDigits: 1, maximumFractionDigits: 1 });
	const dot = (s: number) => (s >= 9 ? 'var(--st-conf)' : s >= 7 ? 'var(--st-agu)' : 'var(--danger)');

	let cur = $state<Review | null>(null);
	let notes = $state('');
	let busy = $state(false);
	let err = $state('');
	function open(r: Review) {
		cur = r;
		notes = r.followup_notes;
		err = '';
	}
	$effect(() => {
		const id = page.url.searchParams.get('id');
		if (id && data && !cur) {
			const r = data.reviews.find((x) => x.id === id);
			if (r) open(r);
		}
	});
	async function done() {
		if (!cur) return;
		busy = true;
		err = '';
		try {
			cur = await put<Review>(`/reviews/${cur.id}/followup`, { status: 'done', notes });
			toasts.show('Tarefa concluída');
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível salvar.';
		} finally {
			busy = false;
		}
	}
	async function toggleHidden() {
		if (!cur) return;
		try {
			cur = await put<Review>(`/reviews/${cur.id}/visibility`, { hidden: !cur.hidden });
			toasts.show(cur.hidden ? 'Escondida da página do salão' : 'Volta a aparecer na página do salão');
			load();
		} catch (x) {
			toasts.error(x);
		}
	}
</script>

{#if failed}
	<Empty text="Não foi possível carregar as avaliações."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !data}
	<div class="skeleton" style="height:240px"></div>
{:else}
	<div class="mets" style="display:grid;grid-template-columns:repeat(auto-fit,minmax(160px,1fr));gap:12px;margin-bottom:16px">
		<div class="card met"><span class="cap">NPS</span><b>{data.nps.answers ? data.nps.score : '—'}</b><span class="d">{data.nps.answers} {data.nps.answers === 1 ? 'resposta' : 'respostas'}</span></div>
		<div class="card met"><span class="cap">Nota média</span><b>{data.nps.answers ? avg(data.nps.average_x10) : '—'}</b><span class="d">De 0 a 10</span></div>
		<div class="card met"><span class="cap">Promotores</span><b>{data.nps.promoters}</b><span class="d">Notas 9 e 10</span></div>
		<div class="card met"><span class="cap">Detratores</span><b>{data.nps.detractors}</b><span class="d">Notas até 6</span></div>
	</div>
	{#if data.by_professional.length > 1}
		<div class="list card" style="margin-bottom:16px">
			{#each data.by_professional as p (p.professional_id)}
				<div class="li"><div class="grow">{p.professional_name}<small>{p.nps.answers} {p.nps.answers === 1 ? 'resposta' : 'respostas'}</small></div><span class="v">NPS {p.nps.score} · média {avg(p.nps.average_x10)}</span></div>
			{/each}
		</div>
	{/if}
	<div class="fin-bar">
		<Seg label="Filtro" bind:value={only} options={[['', 'Todas'], ['open', `Notas baixas a tratar${data.open_followups ? ` (${data.open_followups})` : ''}`]]} />
	</div>
	{#if !data.reviews.length}
		<Empty text={only ? 'Nenhuma nota baixa esperando você.' : 'Nenhuma avaliação ainda. O link vai no recibo por WhatsApp; ligue o envio ao faturar a comanda.'} />
	{:else}
		<table class="tbl">
			<thead><tr><th>Nota</th><th>Cliente</th><th class="opt">Profissional</th><th>Comentário</th><th class="opt">Quando</th></tr></thead>
			<tbody>
				{#each data.reviews as r (r.id)}
					<tr onclick={() => open(r)}>
						<td><span class="tag"><i style="background:{dot(r.score)}"></i>{r.score}</span></td>
						<td>{r.client_name ?? 'Cliente'}{#if r.followup === 'open'}<div style="font-size:12px" class="neg">Tratar</div>{/if}</td>
						<td class="opt">{r.professional_name ?? '—'}</td>
						<td class="sec">{r.comment || '—'}</td>
						<td class="opt sec">{dateTimeBR(r.created_at)}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
{/if}

<Inspector open={!!cur} title={cur ? `Nota ${cur.score}` : ''} subtitle={cur ? `${cur.client_name ?? 'Cliente'} · comanda nº ${cur.order_number}` : ''} onclose={() => (cur = null)}>
	{#if cur}
		{@const r = cur}
		<div class="list card">
			<div class="li"><div class="grow">Profissional</div><span class="v">{r.professional_name ?? '—'}</span></div>
			<div class="li"><div class="grow">Recebida</div><span class="v">{dateTimeBR(r.created_at)}</span></div>
			<div class="li"><div class="grow">Página do salão</div><span class="v">{!r.allow_public ? 'Cliente não autorizou' : r.hidden ? 'Escondida' : r.score >= 7 && r.comment ? 'Aparece' : 'Não aparece (nota ou sem comentário)'}</span></div>
		</div>
		{#if r.comment}<blockquote class="card" style="margin:0;padding:12px 14px">{r.comment}</blockquote>{/if}
		{#if r.followup !== 'none'}
			<h3 class="cap" style="margin:0">Tarefa do gerente</h3>
			{#if r.followup === 'done'}
				<p>Concluída por {r.followup_by_name ?? '—'} em {dateTimeBR(r.followup_at)}: {r.followup_notes}</p>
			{:else if canEdit}
				<Field label="O que foi feito" id="rv-n" help="Ex.: liguei, pedi desculpas e ofereci retorno sem custo."><textarea id="rv-n" class="inp" rows="3" bind:value={notes}></textarea></Field>
				{#if err}<div class="banner err" role="alert">{err}</div>{/if}
				<div><button class="btn pri" disabled={busy || !notes.trim()} onclick={done}><Icon name="check" />Concluir tarefa</button></div>
			{:else}
				<p class="sec">Aguardando o gerente.</p>
			{/if}
		{/if}
		{#if canEdit && r.allow_public}
			<div><button class="btn" onclick={toggleHidden}><Icon name="eye" />{r.hidden ? 'Mostrar na página do salão' : 'Esconder da página do salão'}</button></div>
		{/if}
	{/if}
</Inspector>
