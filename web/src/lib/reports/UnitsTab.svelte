<script lang="ts">
	// Unidades (PL-04): faturamento, comandas, ticket, agenda e estoque de cada
	// unidade lado a lado, com o total da rede.
	import type { UnitReport } from '#lib/api/types.ts';
	import { brl } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import HBars from './HBars.svelte';
	import { ReportLoader } from './useReport.svelte.ts';
	import { exportCsv, cents } from './exporter.ts';

	let { from, to, canExport, onperiod }: { from: string; to: string; canExport: boolean; onperiod: (today: string) => void } = $props();
	const L = new ReportLoader<UnitReport>('/reports/units', (t) => onperiod(t));
	$effect(() => {
		L.load(from, to);
	});
	const r = $derived(L.data);
	const pct = (bp: number) => `${(bp / 100).toLocaleString('pt-BR', { maximumFractionDigits: 1 })}%`;
	function exportar() {
		if (!r) return;
		exportCsv('unidades', `unidades-${r.period.from}-a-${r.period.to}.csv`, [
			['Unidade', 'Faturamento (R$)', 'Comandas', 'Ticket médio (R$)', 'Agendamentos', 'Faltas', 'Estoque a custo (R$)', 'Abaixo do mínimo', 'Profissionais'],
			...r.units.map((u) => [u.name, cents(u.revenue_cents), u.orders, cents(u.ticket_cents), u.appointments, u.no_shows, cents(u.stock_value_cents), u.low_stock, u.professionals]),
			['Total', cents(r.total.revenue_cents), r.total.orders, cents(r.total_ticket_cents), r.total.appointments, r.total.no_shows, cents(r.total.stock_value_cents), r.total.low_stock, r.total.professionals]
		], { from: r.period.from, to: r.period.to });
	}
</script>

{#if L.failed}
	<Empty text="Não foi possível carregar o relatório por unidade."><button class="btn" onclick={() => L.load(from, to)}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !r}
	<div class="skeleton" style="height:320px"></div>
{:else if r.units.length < 2}
	<Empty text="O salão tem uma unidade só. Com o plano Rede, abra outras unidades em Ajustes e compare aqui."><a class="btn" href="/ajustes/unidades">Abrir unidades</a></Empty>
{:else}
	<div class="kpis">
		<div class="kpi"><small>Faturamento da rede</small><span class="v">{brl(r.total.revenue_cents)}</span><small>{r.units.length} unidades</small></div>
		<div class="kpi"><small>Comandas</small><span class="v">{r.total.orders}</span><small>Ticket médio {brl(r.total_ticket_cents)}</small></div>
		<div class="kpi"><small>Agendamentos</small><span class="v">{r.total.appointments}</span><small>{r.total.no_shows} faltas</small></div>
		<div class="kpi"><small>Estoque a custo</small><span class="v">{brl(r.total.stock_value_cents)}</span><small>{r.total.low_stock} {r.total.low_stock === 1 ? "item abaixo" : "itens abaixo"} do mínimo</small></div>
	</div>
	<div class="rp-grid">
		<section class="card rp-card">
			<h2 class="cap">Faturamento por unidade</h2>
			{#if r.total.revenue_cents === 0}<p class="sec rp-empty">Nenhuma comanda fechada no período.</p>{:else}
				<HBars title="Faturamento por unidade" rows={r.units.map((u) => ({ key: u.unit_id, label: u.name, value: u.revenue_cents, text: brl(u.revenue_cents), sub: `${pct(u.share_bp)} da rede` }))} />
			{/if}
		</section>
		<section class="card rp-card" style="grid-column:1/-1">
			<div class="rp-h"><h2 class="cap">Comparativo</h2>{#if canExport}<button class="btn sm" onclick={exportar}><Icon name="down" />Exportar</button>{/if}</div>
			<div style="overflow-x:auto">
				<table class="tbl rp-tbl">
					<thead><tr><th>Unidade</th><th class="num">Faturamento</th><th class="num">Comandas</th><th class="num">Ticket médio</th><th class="num">Agendamentos</th><th class="num">Faltas</th><th class="num">Estoque</th><th class="num">Abaixo do mín.</th><th class="num">Profissionais</th></tr></thead>
					<tbody>
						{#each r.units as u (u.unit_id)}
							<tr><td><b>{u.name}</b></td><td class="num"><b>{brl(u.revenue_cents)}</b></td><td class="num">{u.orders}</td><td class="num">{brl(u.ticket_cents)}</td><td class="num">{u.appointments}</td><td class="num">{u.no_shows}</td><td class="num">{brl(u.stock_value_cents)}</td><td class="num">{u.low_stock}</td><td class="num">{u.professionals}</td></tr>
						{/each}
						<tr style="font-weight:600"><td>Total</td><td class="num">{brl(r.total.revenue_cents)}</td><td class="num">{r.total.orders}</td><td class="num">{brl(r.total_ticket_cents)}</td><td class="num">{r.total.appointments}</td><td class="num">{r.total.no_shows}</td><td class="num">{brl(r.total.stock_value_cents)}</td><td class="num">{r.total.low_stock}</td><td class="num">{r.total.professionals}</td></tr>
					</tbody>
				</table>
			</div>
			<p class="help rp-help">Faturamento e comandas pela data de fechamento; agendamentos pela data do atendimento (sem os cancelados); estoque é o saldo de hoje a preço de custo.</p>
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
</style>
