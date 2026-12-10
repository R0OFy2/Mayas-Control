<script lang="ts">
	// Estoque (RL-06): valor parado, alertas e movimento do período por motivo.
	import type { StockReport } from '#lib/api/types.ts';
	import { brl } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import HBars from './HBars.svelte';
	import { ReportLoader } from './useReport.svelte.ts';
	import { exportCsv, cents } from './exporter.ts';

	let { from, to, canExport, onperiod }: { from: string; to: string; canExport: boolean; onperiod: (today: string) => void } = $props();
	const L = new ReportLoader<StockReport>('/reports/stock', (t) => onperiod(t));
	$effect(() => {
		L.load(from, to);
	});
	const r = $derived(L.data);
	const REASON: Record<string, string> = {
		sale: 'Vendido', consumption: 'Consumido em serviços', purchase: 'Comprado', loss: 'Perdas',
		adjust: 'Ajustes de inventário', transfer: 'Transferências', internal_sale: 'Venda para a equipe', reversal: 'Estornos'
	};
	const why = (k: string) => REASON[k] ?? k;
	function exportar() {
		if (!r) return;
		exportCsv('estoque', `estoque-${r.period.from}-a-${r.period.to}.csv`, [
			['Grupo', 'Nome', 'Movimentos', 'Valor a custo (R$)'],
			['Hoje', 'Valor em estoque', r.now.products, cents(r.now.value_cents)],
			...r.moves.map((m) => ['Movimento', why(m.key), m.count, cents(m.cents)]),
			...r.top_outflow.map((m) => ['Mais saiu', m.key, m.count, cents(m.cents)])
		], { from: r.period.from, to: r.period.to });
	}
</script>

{#if L.failed}
	<Empty text="Não foi possível carregar o relatório de estoque."><button class="btn" onclick={() => L.load(from, to)}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !r}
	<div class="skeleton" style="height:320px"></div>
{:else if r.now.products === 0}
	<Empty text="Nenhum produto com controle de estoque. Cadastre produtos em Estoque."><a class="btn" href="/estoque">Abrir estoque</a></Empty>
{:else}
	<div class="kpis">
		<div class="kpi"><small>Valor em estoque</small><span class="v">{brl(r.now.value_cents)}</span><small>A custo, hoje · {r.now.products} produtos</small></div>
		<a class="kpi kl" href="/estoque?filtro=low"><small>Abaixo do mínimo</small><span class="v" class:warn={r.now.below_min > 0}>{r.now.below_min}</span><small>Ver lista de compras</small></a>
		<a class="kpi kl" href="/estoque?visao=validades"><small>Lotes vencendo em 30 dias</small><span class="v">{r.now.lots_expiring_30d}</span><small>{r.now.lots_expired} vencidos com saldo</small></a>
	</div>
	<div class="rp-grid">
		<section class="card rp-card">
			<div class="rp-h"><h2 class="cap">Movimento do período</h2>{#if canExport}<button class="btn sm" onclick={exportar}><Icon name="down" />Exportar</button>{/if}</div>
			{#if r.moves.length === 0}<p class="sec rp-empty">Nenhum movimento de estoque no período.</p>{:else}
				<table class="tbl rp-tbl">
					<thead><tr><th>Motivo</th><th class="num">Lançamentos</th><th class="num">Valor a custo</th></tr></thead>
					<tbody>{#each r.moves as m (m.key)}<tr><td>{why(m.key)}</td><td class="num">{m.count}</td><td class="num"><b>{brl(m.cents)}</b></td></tr>{/each}</tbody>
				</table>
			{/if}
		</section>
		<section class="card rp-card">
			<h2 class="cap">Produtos que mais saíram</h2>
			{#if r.top_outflow.length === 0}<p class="sec rp-empty">Nenhuma saída no período.</p>{:else}
				<HBars title="Produtos que mais saíram" rows={r.top_outflow.map((m) => ({ key: m.key, label: m.key, value: m.cents, text: brl(m.cents), sub: `${m.count} saídas` }))} />
			{/if}
			<p class="help rp-help">Vendas, consumo em serviços e perdas, a preço de custo.</p>
		</section>
	</div>
{/if}

<style>
	.rp-card { padding: 16px; margin-bottom: 16px; }
	.rp-card h2 { margin: 0 0 12px; }
	.rp-h { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 12px; }
	.rp-h h2 { margin: 0; }
	.rp-empty { margin: 6px 0; font-size: 14px; }
	.rp-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(340px, 1fr)); gap: 0 16px; }
	.rp-tbl tbody tr { cursor: default; }
	.rp-help { margin: 12px 0 0; font-size: 12px; color: var(--text2); }
	.kl { color: inherit; text-decoration: none; }
	.kl:hover { box-shadow: 0 0 0 1px var(--accent); }
	.warn { color: var(--warning-text, var(--text)); }
</style>
