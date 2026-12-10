<script lang="ts">
	// Notas fiscais (FN-09): NFS-e dos serviços e NFC-e dos produtos emitidas
	// pelas comandas. Daqui o financeiro baixa o XML, cancela (com motivo e
	// permissão especial) e reemite a recusada ou cancelada.
	import { get, post, qs } from '#lib/api/client.ts';
	import type { FiscalDoc, FiscalView } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, dateTimeBR } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';

	let { from, to, label }: { from: string; to: string; label: string } = $props();
	type St = 'all' | 'authorized' | 'problem' | 'cancelled';
	let st = $state<St>('all');
	let docs = $state<FiscalDoc[] | null>(null);
	let cfg = $state<FiscalView | null>(null);
	let failed = $state(false);
	let cur = $state<FiscalDoc | null>(null);
	let busy = $state(false);
	const canCancel = $derived(session.can('finance', 'special'));
	const canIssue = $derived(session.can('sales', 'edit') || session.can('finance', 'create'));

	async function load() {
		try {
			docs = await get<FiscalDoc[]>(`/fiscal/documents${qs({ from, to })}`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void from;
		void to;
		docs = null;
		load();
	});
	$effect(() => {
		get<FiscalView>('/fiscal/settings').then((c) => (cfg = c)).catch(() => {});
	});

	const shown = $derived(
		(docs ?? []).filter((d) => (st === 'all' ? true : st === 'problem' ? d.status === 'rejected' || d.status === 'processing' : d.status === st))
	);
	const totals = $derived.by(() => {
		const a = (docs ?? []).filter((d) => d.status === 'authorized');
		return { n: a.length, amount: a.reduce((s, d) => s + d.amount_cents, 0), tax: a.reduce((s, d) => s + d.tax_cents, 0), problems: (docs ?? []).filter((d) => d.status === 'rejected').length };
	});

	const KIND: Record<string, string> = { nfse: 'NFS-e', nfce: 'NFC-e', nfe: 'NF-e' };
	const STATUS: Record<string, string> = { processing: 'Enviando', authorized: 'Autorizada', rejected: 'Recusada', cancelled: 'Cancelada' };

	function swap(d: FiscalDoc, n?: FiscalDoc) {
		if (!docs) return;
		docs = docs.map((x) => (x.id === d.id ? (n && n.id === d.id ? n : x) : x));
		if (n && n.id !== d.id) docs = [n, ...docs];
	}
	async function xml(d: FiscalDoc) {
		try {
			const text = await get<string>(`/fiscal/documents/${d.id}/xml`);
			const a = document.createElement('a');
			a.href = URL.createObjectURL(new Blob([typeof text === 'string' ? text : String(text)], { type: 'application/xml' }));
			a.download = `${KIND[d.kind]?.toLowerCase().replace('-', '')}-${d.series}-${d.number ?? 'sem-numero'}.xml`;
			a.click();
			URL.revokeObjectURL(a.href);
		} catch (e) {
			toasts.error(e);
		}
	}
	async function cancel(d: FiscalDoc) {
		const reason = await dialog.reason(`Cancelar a ${KIND[d.kind]} ${d.number ?? ''}?`, 'A prefeitura ou a Sefaz recebem o motivo (de 15 a 255 letras). O prazo de cancelamento depende da cidade e do tipo de nota.', 'Cancelar nota');
		if (!reason) return;
		busy = true;
		try {
			const n = await post<FiscalDoc>(`/fiscal/documents/${d.id}/cancel`, { reason });
			swap(d, n);
			cur = n;
			toasts.show('Nota cancelada');
		} catch (e) {
			toasts.error(e);
		} finally {
			busy = false;
		}
	}
	async function reissue(d: FiscalDoc) {
		busy = true;
		try {
			const n = await post<FiscalDoc>(`/fiscal/documents/${d.id}/reissue`, {});
			swap(d, n);
			cur = n;
			toasts.show(n.status === 'authorized' ? 'Nota reemitida e autorizada' : n.status === 'rejected' ? 'A nota foi recusada de novo. Veja o motivo.' : 'Nota enviada; o retorno chega em instantes.');
		} catch (e) {
			toasts.error(e);
		} finally {
			busy = false;
		}
	}
</script>

{#if cfg?.simulated}
	<p class="help sim"><Icon name="alert" />Modo simulado: as notas abaixo são de teste e não têm valor fiscal até o provedor ser contratado. <a href="/ajustes/notas-fiscais">Dados fiscais</a></p>
{/if}

{#if failed}
	<Empty text="Não foi possível carregar as notas. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !docs}
	<div class="skeleton" style="height:300px"></div>
{:else}
	<div class="kpis">
		<div class="kpi"><span class="cap">Autorizadas</span><span class="v">{totals.n}</span><small>{brl(totals.amount)} em {label}</small></div>
		<div class="kpi"><span class="cap">Impostos destacados</span><span class="v">{brl(totals.tax)}</span><small>ISS das NFS-e no período</small></div>
		<button class="kpi" class:alert={totals.problems > 0} onclick={() => (st = 'problem')}><span class="cap">Recusadas</span><span class="v">{totals.problems}</span><small>{totals.problems ? 'Corrija e reemita' : 'Nenhuma pendência'}</small></button>
	</div>
	<div class="fin-bar">
		<Seg label="Situação" bind:value={st} options={[['all', 'Todas'], ['authorized', 'Autorizadas'], ['problem', 'Com problema'], ['cancelled', 'Canceladas']]} />
	</div>
	{#if !shown.length}
		<Empty text={docs.length ? 'Nenhuma nota nesta situação.' : `Nenhuma nota emitida em ${label}. Emita pela comanda fechada${cfg?.settings.auto_issue ? '' : ' ou ligue a emissão automática nos dados fiscais'}.`}>
			{#if !docs.length && session.can('settings')}<a class="btn" href="/ajustes/notas-fiscais"><Icon name="gear" />Dados fiscais</a>{/if}
		</Empty>
	{:else}
		<table class="tbl">
			<thead><tr><th>Nota</th><th>Comanda</th><th>Emitida</th><th class="num">Valor</th><th>Situação</th></tr></thead>
			<tbody>
				{#each shown as d (d.id)}
					<tr class="click" onclick={() => (cur = d)}>
						<td><b>{KIND[d.kind]}</b> {d.number ? `nº ${d.number}` : ''}<small class="sub">Série {d.series}{d.environment === 'homologation' ? ' · homologação' : ''}</small></td>
						<td>{d.order_number ? `#${d.order_number}` : '—'}</td>
						<td>{dateTimeBR(d.issued_at ?? d.created_at)}</td>
						<td class="num money">{brl(d.amount_cents)}</td>
						<td><span class="st st-{d.status}"><i></i>{STATUS[d.status]}</span>{#if d.status === 'rejected' && d.error}<small class="sub">{d.error}</small>{/if}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
{/if}

<Inspector open={!!cur} title={cur ? `${KIND[cur.kind]} ${cur.number ? `nº ${cur.number}` : ''}` : ''} subtitle={cur ? STATUS[cur.status] : ''} onclose={() => (cur = null)}>
	{#if cur}
		{@const d = cur}
		<div class="list card">
			<div class="li"><span class="grow">Valor</span><span class="v money">{brl(d.amount_cents)}</span></div>
			{#if d.tax_cents}<div class="li"><span class="grow">ISS</span><span class="v money">{brl(d.tax_cents)}</span></div>{/if}
			<div class="li"><span class="grow">Comanda</span><span class="v">{d.order_number ? `#${d.order_number}` : '—'}</span></div>
			<div class="li"><span class="grow">Série</span><span class="v">{d.series}</span></div>
			{#if d.protocol}<div class="li"><span class="grow">Protocolo</span><span class="v">{d.protocol}</span></div>{/if}
			{#if d.verify_code}<div class="li"><span class="grow">Código de verificação</span><span class="v">{d.verify_code}</span></div>{/if}
			{#if d.access_key}<div class="li"><span class="grow">Chave de acesso<small style="word-break:break-all">{d.access_key}</small></span></div>{/if}
			<div class="li"><span class="grow">Emitida por</span><span class="v">{d.created_by_name ?? 'Automático'}</span></div>
			{#if d.attempts > 1}<div class="li"><span class="grow">Tentativas de envio</span><span class="v">{d.attempts}</span></div>{/if}
		</div>
		{#if d.status === 'rejected' && d.error}<p class="err-box"><b>Motivo da recusa:</b> {d.error}</p>{/if}
		{#if d.status === 'processing'}<p class="help">Aguardando o retorno da prefeitura ou da Sefaz. O sistema tenta de novo sozinho a cada 15 minutos.</p>{/if}
		{#if d.status === 'cancelled'}<p class="help"><b>Cancelada</b> em {dateTimeBR(d.cancelled_at)}: {d.cancel_reason}</p>{/if}
		<div class="row-flex" style="margin-top:12px;flex-wrap:wrap">
			{#if d.status === 'authorized' || d.status === 'cancelled'}<button class="btn" onclick={() => xml(d)}><Icon name="down" />Baixar XML</button>{/if}
			{#if d.status === 'authorized' && canCancel}<button class="btn danger" disabled={busy} onclick={() => cancel(d)}><Icon name="ban" />Cancelar nota</button>{/if}
			{#if (d.status === 'rejected' || d.status === 'cancelled') && canIssue}<button class="btn pri" disabled={busy} onclick={() => reissue(d)}><Icon name="repeat" />Reemitir</button>{/if}
			{#if d.order_id}<a class="btn ghost" href="/comandas?id={d.order_id}">Abrir comanda</a>{/if}
		</div>
	{/if}
</Inspector>

<style>
	.sub { display: block; color: var(--text2); font-size: 12px; margin-top: 2px; }
	.st { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; }
	.st i { width: 8px; height: 8px; border-radius: 50%; background: var(--st-fat); }
	.st-authorized i { background: var(--st-conf); }
	.st-processing i { background: var(--st-agu); }
	.st-rejected i { background: var(--st-canc); }
	.click { cursor: pointer; }
	.sim { display: flex; gap: 6px; align-items: center; margin: 0 0 12px; }
	.err-box { margin: 12px 0 0; padding: 10px 12px; border-radius: 10px; background: var(--fill); box-shadow: inset 3px 0 0 var(--st-canc); font-size: 14px; }
</style>
