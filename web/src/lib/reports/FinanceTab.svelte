<script lang="ts">
	// Relatório financeiro (RL-02): recebimentos por forma, despesas por
	// categoria, entradas e saídas por dia e histórico de caixa.
	import { get, qs } from '#lib/api/client.ts';
	import type { FinanceReport, MoneyLine } from '#lib/api/types.ts';
	import { brl, dateTimeBR } from '#lib/format.ts';
	import { ddmm } from '#lib/agenda/status.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Bars from './Bars.svelte';
	import { exportCsv, cents } from './exporter.ts';

	let { from, to, canExport, onperiod }: { from: string; to: string; canExport: boolean; onperiod: (today: string) => void } = $props();
	let r = $state<FinanceReport | null>(null);
	let failed = $state(false);
	let seq = 0;
	async function load() {
		const n = ++seq;
		try {
			const x = await get<FinanceReport>(`/reports/finance${qs({ from: from || null, to: to || null })}`);
			if (n !== seq) return;
			r = x;
			failed = false;
			onperiod(x.period.today);
		} catch {
			if (n === seq) failed = true;
		}
	}
	$effect(() => {
		void from;
		void to;
		load();
	});
	const short = (c: number) => (c >= 100000 ? `R$ ${Math.round(c / 100000).toLocaleString('pt-BR')} mil` : brl(c).replace(',00', ''));
	const bars = $derived((r?.daily ?? []).map((x) => ({ key: x.day, label: ddmm(x.day), value: x.in_cents, tip: `${ddmm(x.day)} · saídas ${brl(x.out_cents)}` })));
	function exportar() {
		if (!r) return;
		const line = (kind: string, l: MoneyLine) => [kind, l.name, l.count, cents(l.gross_cents), cents(l.fee_cents), cents(l.net_cents)];
		exportCsv('financeiro', `financeiro-${r.period.from}-a-${r.period.to}.csv`, [
			['Tipo', 'Nome', 'Lançamentos', 'Bruto (R$)', 'Taxas (R$)', 'Líquido (R$)'],
			...r.receipts.map((l) => line('Recebimento', l)),
			...r.expenses.map((l) => line('Despesa', l))
		], { from: r.period.from, to: r.period.to });
	}
</script>

{#snippet lines(title: string, list: MoneyLine[], empty: string, fees: boolean)}
	<section class="card rp-card">
		<h2 class="cap">{title}</h2>
		{#if list.length === 0}
			<p class="sec rp-empty">{empty}</p>
		{:else}
			<table class="tbl rp-tbl">
				<thead><tr><th>{fees ? 'Forma' : 'Categoria'}</th><th class="num">Qtd.</th><th class="num">Bruto</th>{#if fees}<th class="num">Taxas</th>{/if}<th class="num">Líquido</th></tr></thead>
				<tbody>
					{#each list as l (l.name)}
						<tr><td>{l.name}</td><td class="num">{l.count}</td><td class="num">{brl(l.gross_cents)}</td>{#if fees}<td class="num">{brl(l.fee_cents)}</td>{/if}<td class="num"><b>{brl(l.net_cents)}</b></td></tr>
					{/each}
				</tbody>
			</table>
		{/if}
	</section>
{/snippet}

{#if failed}
	<Empty text="Não foi possível carregar o relatório financeiro."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !r}
	<div class="skeleton" style="height:320px"></div>
{:else}
	<div class="kpis">
		<div class="kpi"><small>Recebido (líquido)</small><span class="v">{brl(r.in_cents)}</span><small>Taxas de cartão {brl(r.fees_cents)}</small></div>
		<div class="kpi"><small>Pago</small><span class="v">{brl(r.out_cents)}</span><small>Despesas baixadas</small></div>
		<div class="kpi"><small>Resultado do caixa</small><span class="v" class:neg={r.in_cents - r.out_cents < 0}>{brl(r.in_cents - r.out_cents)}</span><small>Recebido menos pago</small></div>
	</div>
	<section class="card rp-card">
		<div class="rp-h"><h2 class="cap">Recebido por dia</h2>{#if canExport}<button class="btn sm" onclick={exportar}><Icon name="down" />Exportar</button>{/if}</div>
		{#if r.in_cents === 0}
			<p class="sec rp-empty">Nada recebido no período.</p>
		{:else}
			<Bars title="Recebido por dia" {bars} fmt={short} height={160} />
		{/if}
	</section>
	<div class="rp-grid">
		{@render lines('Recebimentos por forma de pagamento', r.receipts, 'Nenhum recebimento baixado no período.', true)}
		{@render lines('Despesas por categoria', r.expenses, 'Nenhuma despesa paga no período.', false)}
	</div>
	<section class="card rp-card">
		<div class="rp-h"><h2 class="cap">Histórico de caixa</h2><a class="btn sm" href="/financeiro?visao=extrato">Ver extrato</a></div>
		{#if r.cash.length === 0}
			<p class="sec rp-empty">Nenhum caixa aberto no período.</p>
		{:else}
			<div class="rp-scroll">
				<table class="tbl rp-tbl">
					<thead><tr><th>Abertura</th><th>Fechamento</th><th>Conta</th><th>Operador</th><th class="num">Fundo</th><th class="num">Esperado</th><th class="num">Diferença</th><th>Conferido</th></tr></thead>
					<tbody>
						{#each r.cash as c (c.id)}
							<tr>
								<td>{dateTimeBR(c.opened_at)}</td>
								<td>{c.closed_at ? dateTimeBR(c.closed_at) : 'Aberto'}</td>
								<td>{c.account}</td><td>{c.operator}</td>
								<td class="num">{brl(c.opening_cents)}</td>
								<td class="num">{c.status === 'closed' ? brl(c.expected_cents) : '–'}</td>
								<td class="num" class:neg={c.diff_cents < 0}>{c.status === 'closed' ? brl(c.diff_cents) : '–'}</td>
								<td>{c.checked ? 'Sim' : 'Não'}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		{/if}
	</section>
{/if}

<style>
	.rp-card { padding: 16px; margin-bottom: 16px; }
	.rp-card h2 { margin: 0 0 10px; }
	.rp-h { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 6px; }
	.rp-h h2 { margin: 0; }
	.rp-empty { margin: 6px 0; font-size: 14px; }
	.rp-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(340px, 1fr)); gap: 16px; }
	.rp-tbl tbody tr { cursor: default; }
	.rp-scroll { overflow-x: auto; }
	.neg { color: var(--danger); }
</style>
