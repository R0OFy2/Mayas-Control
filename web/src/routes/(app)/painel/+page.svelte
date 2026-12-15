<script lang="ts">
	// Painel inicial (RL-01): vendas, clientes, comandas e agendamentos do
	// período, comparados com o período anterior de mesmo tamanho.
	import { get, qs } from '#lib/api/client.ts';
	import type { ApptStatus, Dashboard, Ranked } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { brl } from '#lib/format.ts';
	import { STATUS, ddmm, shortDay } from '#lib/agenda/status.ts';
	import Page from '#lib/ui/Page.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import PeriodPicker from '#lib/reports/PeriodPicker.svelte';
	import Bars from '#lib/reports/Bars.svelte';
	import { delta, label } from '#lib/reports/period.ts';
	import { exportCsv, cents } from '#lib/reports/exporter.ts';

	let d = $state<Dashboard | null>(null);
	let failed = $state(false);
	let from = $state('');
	let to = $state('');
	let today = $state('');
	let seq = 0;
	async function load() {
		const n = ++seq;
		try {
			const r = await get<Dashboard>(`/reports/dashboard${qs({ from: from || null, to: to || null })}`);
			if (n !== seq) return;
			d = r;
			failed = false;
			today = r.period.today;
			if (!from) {
				from = r.period.from;
				to = r.period.to;
			}
		} catch {
			if (n === seq) failed = true;
		}
	}
	$effect(() => {
		void from;
		void to;
		load();
	});
	const canExport = $derived(session.can('reports', 'special'));
	const bars = $derived(
		(d?.daily ?? []).map((x) => ({ key: x.day, label: (d?.daily.length ?? 0) > 14 ? ddmm(x.day) : shortDay(x.day), value: x.cents, tip: `${ddmm(x.day)} · ${x.count} ${x.count === 1 ? 'comanda' : 'comandas'}` }))
	);
	const short = (c: number) => (c >= 100000 ? `R$ ${Math.round(c / 100000).toLocaleString('pt-BR')} mil` : brl(c).replace(',00', ''));
	const apptTotal = $derived((d?.appointments ?? []).reduce((t, x) => t + x.count, 0));
	function exportar() {
		if (!d) return;
		exportCsv('painel', `painel-${d.period.from}-a-${d.period.to}.csv`, [
			['Dia', 'Vendas (R$)', 'Comandas'],
			...d.daily.map((x) => [x.day, cents(x.cents), x.count])
		], { from: d.period.from, to: d.period.to });
	}
</script>

{#snippet kpi(name: string, value: string, k: { value: number; previous: number; delta_bp: number | null }, prev: string)}
	<div class="kpi">
		<small>{name}</small>
		<span class="v">{value}</span>
		<small class="dl">
			{#if k.delta_bp !== null}
				<span class:up={k.delta_bp > 0} class:down={k.delta_bp < 0}>{k.delta_bp > 0 ? '▲' : k.delta_bp < 0 ? '▼' : '='} {delta(k.delta_bp)}</span> vs. {prev}
			{:else}
				Sem base no período anterior
			{/if}
		</small>
	</div>
{/snippet}

{#snippet rank(title: string, list: Ranked[], unit: string)}
	<section class="card pn-card">
		<h2 class="cap">{title}</h2>
		{#if list.length === 0}
			<p class="sec pn-empty">Nada no período.</p>
		{:else}
			<ol class="pn-rank">
				{#each list as r, i (r.id ?? r.name)}
					<li>
						<span class="pn-n">{i + 1}</span>
						<span class="grow"><b>{r.name}</b><small class="sec">{r.count} {unit}</small></span>
						<span class="num">{brl(r.cents)}</span>
						<span class="prog" aria-hidden="true"><span style="width:{(r.cents / Math.max(1, list[0]!.cents)) * 100}%"></span></span>
					</li>
				{/each}
			</ol>
		{/if}
	</section>
{/snippet}

<Page title="Painel" subtitle={d ? `${label(d.period.from, d.period.to)}${d.own_only ? ' · só os seus atendimentos' : ''}` : ''}>
	{#snippet actions()}
		<span class="sp"></span>
		<PeriodPicker bind:from bind:to {today} />
		{#if canExport && d}<button class="btn" onclick={exportar}><Icon name="down" />Exportar</button>{/if}
		{#if session.can('reports', 'view_all')}<a class="btn" href="/relatorios">Relatórios</a>{/if}
	{/snippet}
	{#if failed}
		<Empty text="Não foi possível carregar o painel."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
	{:else if !d}
		<div class="kpis">{#each [0, 1, 2, 3] as i (i)}<div class="skeleton" style="height:92px"></div>{/each}</div>
		<div class="skeleton" style="height:240px"></div>
	{:else}
		{@const prev = label(d.previous.from, d.previous.to)}
		<div class="kpis">
			{@render kpi('Vendas', brl(d.sales.value), d.sales, prev)}
			{@render kpi('Clientes atendidos', d.clients.value.toLocaleString('pt-BR'), d.clients, prev)}
			{@render kpi('Comandas faturadas', d.orders.value.toLocaleString('pt-BR'), d.orders, prev)}
			{@render kpi('Ticket médio', brl(d.ticket.value), d.ticket, prev)}
		</div>

		<section class="card pn-card">
			<div class="pn-h">
				<h2 class="cap">Vendas por dia</h2>
				<span class="sec pn-split">Serviços {brl(d.services_cents)} · Produtos {brl(d.products_cents)}</span>
			</div>
			{#if d.sales.value === 0}
				<p class="sec pn-empty">Nenhuma comanda faturada no período. As vendas aparecem aqui assim que a primeira comanda for fechada.</p>
			{:else}
				<Bars title="Vendas por dia" {bars} fmt={short} />
			{/if}
		</section>

		<div class="pn-grid">
			<section class="card pn-card">
				<h2 class="cap">Agendamentos <span class="sec">({apptTotal})</span></h2>
				{#if apptTotal === 0}
					<p class="sec pn-empty">Nenhum agendamento no período.</p>
				{:else}
					<ul class="pn-st">
						{#each d.appointments as a (a.key)}
							{@const st = STATUS[a.key as ApptStatus]}
							<li><i style="background:{st?.color}"></i><span class="grow">{st?.label ?? a.key}</span><b class="num">{a.count}</b><small class="sec num">{Math.round((a.count / apptTotal) * 100)}%</small></li>
						{/each}
					</ul>
				{/if}
				<h2 class="cap" style="margin-top:14px">Comandas</h2>
				<ul class="pn-st">
					<li><span class="grow">Abertas</span><b class="num">{d.order_counts.open}</b></li>
					<li><span class="grow">Faturadas</span><b class="num">{d.order_counts.billed}</b></li>
					<li><span class="grow">Canceladas</span><b class="num">{d.order_counts.cancelled}</b></li>
				</ul>
			</section>
			{@render rank('Serviços que mais venderam', d.top_services, 'vendidos')}
			{@render rank('Produtos que mais venderam', d.top_products, 'unidades')}
			{#if !d.own_only}{@render rank('Profissionais', d.top_professionals, 'comandas')}{/if}
		</div>
	{/if}
</Page>

<style>
	.dl .up { color: var(--text); font-weight: 600; }
	.dl .down { color: var(--danger); font-weight: 600; }
	.pn-card { padding: 16px; margin-bottom: 16px; }
	.pn-card h2 { margin: 0 0 10px; }
	.pn-h { display: flex; justify-content: space-between; align-items: baseline; gap: 12px; flex-wrap: wrap; }
	.pn-split { font-size: 13px; }
	.pn-empty { margin: 8px 0; font-size: 14px; }
	.pn-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(300px, 1fr)); gap: 16px; align-items: start; }
	.pn-grid .pn-card { margin: 0; }
	.pn-st { list-style: none; margin: 0; padding: 0; display: grid; gap: 2px; }
	.pn-st li { display: flex; align-items: center; gap: 8px; min-height: 30px; font-size: 14px; }
	.pn-st .grow { flex: 1; }
	.pn-st i { width: 8px; height: 8px; border-radius: 50%; flex: none; }
	.pn-st small { width: 36px; text-align: right; }
	.num { font-variant-numeric: tabular-nums; }
	.pn-rank { list-style: none; margin: 0; padding: 0; display: grid; gap: 10px; }
	.pn-rank li { display: grid; grid-template-columns: 20px 1fr auto; gap: 2px 8px; align-items: center; font-size: 14px; }
	.pn-rank .grow { display: grid; min-width: 0; }
	.pn-rank .grow b { font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.pn-rank small { font-size: 12px; }
	.pn-rank .prog { grid-column: 2 / 4; margin: 0; height: 4px; }
	.pn-n { color: var(--text2); font-size: 12px; font-variant-numeric: tabular-nums; }
</style>
