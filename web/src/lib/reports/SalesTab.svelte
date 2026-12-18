<script lang="ts">
	// Vendas e rankings (RL-06): por forma de pagamento, por categoria, por
	// dia da semana e hora (mapa de calor) e os mais vendidos.
	import type { SalesReport, Ranked } from '#lib/api/types.ts';
	import { brl } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Bars from './Bars.svelte';
	import HBars from './HBars.svelte';
	import { ReportLoader } from './useReport.svelte.ts';
	import { exportCsv, cents } from './exporter.ts';

	let { from, to, canExport, onperiod }: { from: string; to: string; canExport: boolean; onperiod: (today: string) => void } = $props();
	const L = new ReportLoader<SalesReport>('/reports/sales', (t) => onperiod(t));
	$effect(() => {
		L.load(from, to);
	});
	const r = $derived(L.data);
	const DAYS = ['Domingo', 'Segunda', 'Terça', 'Quarta', 'Quinta', 'Sexta', 'Sábado'];
	// Semana começa na segunda, como na agenda.
	const ORDER = [1, 2, 3, 4, 5, 6, 0];
	const total = $derived((r?.by_method ?? []).reduce((a, m) => a + m.cents, 0));
	const orders = $derived((r?.by_weekday ?? []).reduce((a, m) => a + m.orders, 0));
	const short = (c: number) => (c >= 100000 ? `R$ ${Math.round(c / 100000).toLocaleString('pt-BR')} mil` : brl(c).replace(',00', ''));
	const week = $derived(ORDER.map((d) => {
		const w = r?.by_weekday[d];
		return { key: String(d), label: DAYS[d]!.slice(0, 3), value: w?.cents ?? 0, tip: `${DAYS[d]} · ${w?.orders ?? 0} comandas` };
	}));
	// Horas com movimento (mínimo das 8h às 20h).
	const hours = $derived.by(() => {
		let lo = 8, hi = 20;
		for (const row of r?.heat ?? []) row.forEach((n, h) => { if (n > 0) { lo = Math.min(lo, h); hi = Math.max(hi, h); } });
		return Array.from({ length: hi - lo + 1 }, (_, i) => lo + i);
	});
	const hmax = $derived(Math.max(1, ...(r?.heat ?? []).flat()));
	// Escala sequencial de um tom: 5 degraus da cor de destaque.
	const level = (n: number) => (n === 0 ? 0 : Math.min(5, Math.ceil((n / hmax) * 5)));
	let cell = $state('');
	const share = (c: number) => (total ? `${Math.round((c * 100) / total)}%` : '');
	const slices = (list: { key: string; cents: number; count: number }[]) => list.map((m) => ({ key: m.key, label: m.key, value: m.cents, text: brl(m.cents), sub: share(m.cents) }));
	function exportar() {
		if (!r) return;
		const rk = (t: string, l: Ranked[]) => l.map((x, i) => [t, i + 1, x.name, x.count, cents(x.cents)]);
		exportCsv('vendas', `vendas-${r.period.from}-a-${r.period.to}.csv`, [
			['Grupo', 'Posição', 'Nome', 'Quantidade', 'Valor (R$)'],
			...r.by_method.map((m, i) => ['Forma de pagamento', i + 1, m.key, m.count, cents(m.cents)]),
			...r.by_category.map((m, i) => ['Categoria', i + 1, m.key, m.count, cents(m.cents)]),
			...ORDER.map((d, i) => ['Dia da semana', i + 1, DAYS[d], r.by_weekday[d]?.orders ?? 0, cents(r.by_weekday[d]?.cents ?? 0)]),
			...rk('Serviço', r.top_services), ...rk('Produto', r.top_products), ...rk('Profissional', r.top_professionals),
			...r.top_clients.map((x, i) => ['Cliente', i + 1, x.name, x.orders, cents(x.cents)])
		], { from: r.period.from, to: r.period.to });
	}
</script>

{#snippet rank(title: string, list: { name: string; cents: number; count: number }[], unit: string, href?: (i: number) => string | null)}
	<section class="card rp-card">
		<h2 class="cap">{title}</h2>
		{#if list.length === 0}<p class="sec rp-empty">Nada no período.</p>{:else}
			<ol class="rk">
				{#each list.slice(0, 10) as x, i (i)}
					{@const h = href?.(i)}
					<li><span class="rk-i">{i + 1}</span>{#if h}<a href={h}>{x.name}</a>{:else}<span>{x.name}</span>{/if}<span class="rk-c">{x.count} {unit}</span><b>{brl(x.cents)}</b></li>
				{/each}
			</ol>
		{/if}
	</section>
{/snippet}

{#if L.failed}
	<Empty text="Não foi possível carregar o relatório de vendas."><button class="btn" onclick={() => L.load(from, to)}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !r}
	<div class="skeleton" style="height:320px"></div>
{:else if total === 0}
	<Empty text="Nenhuma comanda faturada no período. Escolha outro período ou fature comandas em Comandas." />
{:else}
	<div class="kpis">
		<div class="kpi"><small>Vendido</small><span class="v">{brl(total)}</span><small>Comandas faturadas</small></div>
		<div class="kpi"><small>Comandas</small><span class="v">{orders}</span><small>Ticket médio {brl(orders ? Math.round(total / orders) : 0)}</small></div>
		<div class="kpi"><small>Melhor dia</small><span class="v">{DAYS[[...r.by_weekday].sort((a, b) => b.cents - a.cents)[0]?.weekday ?? 0]}</span><small>Pelo valor vendido</small></div>
	</div>
	<div class="rp-grid">
		<section class="card rp-card">
			<div class="rp-h"><h2 class="cap">Por forma de pagamento</h2>{#if canExport}<button class="btn sm" onclick={exportar}><Icon name="down" />Exportar</button>{/if}</div>
			<HBars title="Por forma de pagamento" rows={slices(r.by_method)} />
		</section>
		<section class="card rp-card">
			<h2 class="cap">Por categoria</h2>
			<HBars title="Por categoria" rows={slices(r.by_category.slice(0, 8))} />
		</section>
	</div>
	<div class="rp-grid">
		<section class="card rp-card">
			<h2 class="cap">Por dia da semana</h2>
			<Bars title="Vendido por dia da semana" bars={week} fmt={short} height={170} />
		</section>
		<section class="card rp-card">
			<div class="rp-h"><h2 class="cap">Comandas por dia e hora</h2><span class="sec hm-cell" role="status">{cell}</span></div>
			<div class="hm" style="grid-template-columns: 32px repeat({hours.length}, minmax(14px, 1fr))" role="img" aria-label="Mapa de calor de comandas por dia da semana e hora">
				<span></span>
				{#each hours as h (h)}<span class="hm-x">{h % 2 === 0 ? `${h}h` : ''}</span>{/each}
				{#each ORDER as d (d)}
					<span class="hm-y">{DAYS[d]!.slice(0, 3)}</span>
					{#each hours as h (h)}
						{@const n = r.heat[d]?.[h] ?? 0}
						<span class="hm-c l{level(n)}" role="presentation" title="{DAYS[d]}, {h}h: {n} comandas"
							onpointerenter={() => (cell = `${DAYS[d]}, ${h}h: ${n} ${n === 1 ? 'comanda' : 'comandas'}`)} onpointerleave={() => (cell = '')}></span>
					{/each}
				{/each}
			</div>
			<div class="hm-leg"><span>Menos</span>{#each [0, 1, 2, 3, 4, 5] as l (l)}<span class="hm-c l{l}"></span>{/each}<span>Mais</span></div>
		</section>
	</div>
	<div class="rp-grid">
		{@render rank('Serviços mais vendidos', r.top_services, '×')}
		{@render rank('Produtos mais vendidos', r.top_products, 'un.')}
		{@render rank('Profissionais', r.top_professionals, 'comandas')}
		{@render rank('Clientes que mais compraram', r.top_clients.map((c) => ({ name: c.name, cents: c.cents, count: c.orders })), 'comandas', (i) => `/clientes/${r.top_clients[i]?.client_id}`)}
	</div>
{/if}

<style>
	.rp-card { padding: 16px; margin-bottom: 16px; }
	.rp-card h2 { margin: 0 0 12px; }
	.rp-h { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 12px; }
	.rp-h h2 { margin: 0; }
	.rp-empty { margin: 6px 0; font-size: 14px; }
	.rp-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(340px, 1fr)); gap: 0 16px; }
	.rk { list-style: none; margin: 0; padding: 0; display: grid; gap: 2px; }
	.rk li { display: grid; grid-template-columns: 22px 1fr auto auto; gap: 10px; align-items: center; font-size: 14px; padding: 6px 0; border-bottom: 1px solid var(--sep); }
	.rk li:last-child { border-bottom: 0; }
	.rk li > :nth-child(2) { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.rk a { color: var(--text); }
	.rk-i { color: var(--text2); font-variant-numeric: tabular-nums; }
	.rk-c { color: var(--text2); font-size: 12px; white-space: nowrap; }
	.rk b { font-variant-numeric: tabular-nums; }
	.hm { display: grid; gap: 2px; align-items: center; }
	.hm-x, .hm-y { font-size: 11px; color: var(--text2); }
	.hm-x { text-align: left; white-space: nowrap; overflow: visible; }
	.hm-c { display: block; height: 18px; border-radius: 3px; background: var(--fill2); }
	.hm-c.l1 { background: color-mix(in srgb, var(--accent) 22%, var(--surface)); }
	.hm-c.l2 { background: color-mix(in srgb, var(--accent) 40%, var(--surface)); }
	.hm-c.l3 { background: color-mix(in srgb, var(--accent) 58%, var(--surface)); }
	.hm-c.l4 { background: color-mix(in srgb, var(--accent) 78%, var(--surface)); }
	.hm-c.l5 { background: var(--accent); }
	.hm-leg { display: flex; gap: 3px; align-items: center; justify-content: flex-end; margin-top: 10px; font-size: 11px; color: var(--text2); }
	.hm-leg .hm-c { width: 12px; height: 12px; }
	.hm-leg span:first-child { margin-right: 4px; }
	.hm-leg span:last-child { margin-left: 4px; }
	.hm-cell { font-size: 12px; min-height: 16px; }
</style>
