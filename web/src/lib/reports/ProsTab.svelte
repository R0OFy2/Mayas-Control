<script lang="ts">
	// Desempenho por profissional (RL-05): faturamento, atendimentos, ticket,
	// fidelização, clientes novas, ocupação e comissão.
	import type { ProReport } from '#lib/api/types.ts';
	import { brl, pct } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import HBars from './HBars.svelte';
	import { ReportLoader } from './useReport.svelte.ts';
	import { exportCsv, cents } from './exporter.ts';

	let { from, to, canExport, onperiod }: { from: string; to: string; canExport: boolean; onperiod: (today: string) => void } = $props();
	const L = new ReportLoader<ProReport>('/reports/professionals', (t) => onperiod(t));
	$effect(() => {
		L.load(from, to);
	});
	const r = $derived(L.data);
	const rows = $derived(r?.rows ?? []);
	const total = $derived(rows.reduce((a, x) => a + x.services_cents + x.products_cents, 0));
	const bars = $derived(rows.filter((x) => x.services_cents + x.products_cents > 0).map((x) => ({
		key: x.professional_id, label: x.display_name, value: x.services_cents + x.products_cents,
		text: brl(x.services_cents + x.products_cents), sub: total ? pct(Math.round(((x.services_cents + x.products_cents) * 10000) / total)) : ''
	})));
	function exportar() {
		if (!r) return;
		exportCsv('profissionais', `profissionais-${r.period.from}-a-${r.period.to}.csv`, [
			['Profissional', 'Atendimentos', 'Serviços (R$)', 'Produtos (R$)', 'Comandas', 'Ticket médio (R$)', 'Clientes', 'Voltaram (%)', 'Novas no salão', 'Ocupação (%)', 'Comissão (R$)'],
			...rows.map((x) => [x.display_name, x.services, cents(x.services_cents), cents(x.products_cents), x.orders, cents(x.ticket_cents), x.clients, (x.loyalty_bp / 100).toFixed(1).replace('.', ','), x.new_clients, (x.occupancy_bp / 100).toFixed(1).replace('.', ','), cents(x.commission_cents)])
		], { from: r.period.from, to: r.period.to });
	}
</script>

{#if L.failed}
	<Empty text="Não foi possível carregar o relatório de profissionais."><button class="btn" onclick={() => L.load(from, to)}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !r}
	<div class="skeleton" style="height:320px"></div>
{:else if rows.length === 0}
	<Empty text="Nenhuma profissional ativa. Cadastre a equipe em Ajustes > Equipe." />
{:else}
	{#if !r.own_only}
		<section class="card rp-card">
			<div class="rp-h"><h2 class="cap">Faturamento por profissional</h2>{#if canExport}<button class="btn sm" onclick={exportar}><Icon name="down" />Exportar</button>{/if}</div>
			{#if bars.length === 0}<p class="sec rp-empty">Nenhuma venda com profissional no período.</p>{:else}<HBars title="Faturamento por profissional" rows={bars} />{/if}
		</section>
	{/if}
	<section class="card rp-card">
		<div class="rp-h"><h2 class="cap">{r.own_only ? 'Seu desempenho' : 'Indicadores'}</h2>{#if canExport && r.own_only}<button class="btn sm" onclick={exportar}><Icon name="down" />Exportar</button>{/if}</div>
		<div class="rp-scroll">
			<table class="tbl rp-tbl">
				<thead><tr><th>Profissional</th><th class="num">Atend.</th><th class="num">Serviços</th><th class="num opt">Produtos</th><th class="num">Ticket</th><th class="num">Clientes</th><th class="num" title="Clientes que já vieram ao menos duas vezes com ela">Voltaram</th><th class="num opt" title="Primeira visita ao salão no período">Novas</th><th class="num">Ocupação</th><th class="num opt">Comissão</th></tr></thead>
				<tbody>
					{#each rows as x (x.professional_id)}
						<tr>
							<td><span class="dot" style="background:{x.color}"></span>{x.display_name}</td>
							<td class="num">{x.services}</td>
							<td class="num">{brl(x.services_cents)}</td>
							<td class="num opt">{brl(x.products_cents)}</td>
							<td class="num">{x.orders ? brl(x.ticket_cents) : '–'}</td>
							<td class="num">{x.clients}</td>
							<td class="num">{x.clients ? pct(x.loyalty_bp) : '–'}</td>
							<td class="num opt">{x.new_clients}</td>
							<td class="num" title="{Math.round(x.busy_min / 60)} h agendadas de {Math.round(x.available_min / 60)} h de expediente">{x.available_min ? pct(x.occupancy_bp) : '–'}</td>
							<td class="num opt">{brl(x.commission_cents)}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
		<p class="help rp-help">Voltaram: clientes do período que já vieram ao menos duas vezes com ela. Ocupação: tempo agendado dentro do expediente. Comissão pela data de competência.</p>
	</section>
{/if}

<style>
	.rp-card { padding: 16px; margin-bottom: 16px; }
	.rp-h { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 10px; }
	.rp-h h2 { margin: 0; }
	.rp-empty { margin: 6px 0; font-size: 14px; }
	.rp-tbl tbody tr { cursor: default; }
	.rp-scroll { overflow-x: auto; }
	.rp-help { margin: 10px 0 0; font-size: 12px; color: var(--text2); }
	.dot { display: inline-block; width: 8px; height: 8px; border-radius: 50%; margin-right: 8px; vertical-align: 1px; }
</style>
