<script lang="ts">
	// Mensagens (RL-06): envios por tipo com entrega e leitura, e a caixa de
	// entrada (conversas, respostas e tempo até responder).
	import type { MessagesReport } from '#lib/api/types.ts';
	import { pct } from '#lib/format.ts';
	import { kindLabel } from '#lib/marketing/labels.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import { ReportLoader } from './useReport.svelte.ts';
	import { exportCsv } from './exporter.ts';

	let { from, to, canExport, onperiod }: { from: string; to: string; canExport: boolean; onperiod: (today: string) => void } = $props();
	const L = new ReportLoader<MessagesReport>('/reports/messages', (t) => onperiod(t));
	$effect(() => {
		L.load(from, to);
	});
	const r = $derived(L.data);
	const sum = (k: 'total' | 'delivered' | 'read' | 'failed' | 'simulated') => (r?.by_kind ?? []).reduce((a, x) => a + x[k], 0);
	const total = $derived(sum('total'));
	const rate = (n: number, d: number) => (d ? pct(Math.round((n * 10000) / d)) : '–');
	const mins = (m: number | null) => (m === null ? '–' : m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${m % 60 ? `${m % 60} min` : ''}`.trim());
	function exportar() {
		if (!r) return;
		exportCsv('mensagens', `mensagens-${r.period.from}-a-${r.period.to}.csv`, [
			['Tipo', 'Enviadas', 'Entregues', 'Lidas', 'Falharam', 'Simuladas'],
			...r.by_kind.map((x) => [kindLabel(x.kind), x.total, x.delivered, x.read, x.failed, x.simulated])
		], { from: r.period.from, to: r.period.to });
	}
</script>

{#if L.failed}
	<Empty text="Não foi possível carregar o relatório de mensagens."><button class="btn" onclick={() => L.load(from, to)}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !r}
	<div class="skeleton" style="height:320px"></div>
{:else}
	<div class="kpis">
		<div class="kpi"><small>Mensagens enviadas</small><span class="v">{total}</span><small>{sum('simulated')} simuladas (sem provedor)</small></div>
		<div class="kpi"><small>Entregues</small><span class="v">{rate(sum('delivered'), total - sum('simulated'))}</span><small>Lidas {rate(sum('read'), total - sum('simulated'))}</small></div>
		<div class="kpi"><small>Falharam</small><span class="v" class:neg={sum('failed') > 0}>{sum('failed')}</span><small><a href="/marketing?visao=mensagens">Ver na central de mensagens</a></small></div>
	</div>
	<section class="card rp-card">
		<div class="rp-h"><h2 class="cap">Envios por tipo</h2>{#if canExport && total > 0}<button class="btn sm" onclick={exportar}><Icon name="down" />Exportar</button>{/if}</div>
		{#if total === 0}<p class="sec rp-empty">Nenhuma mensagem enviada no período.</p>{:else}
			<div class="rp-scroll">
				<table class="tbl rp-tbl">
					<thead><tr><th>Tipo</th><th class="num">Enviadas</th><th class="num">Entregues</th><th class="num">Lidas</th><th class="num">Falharam</th></tr></thead>
					<tbody>
						{#each r.by_kind as x (x.kind)}
							<tr><td>{kindLabel(x.kind)}</td><td class="num">{x.total}</td><td class="num">{x.delivered}</td><td class="num">{x.read}</td><td class="num" class:neg={x.failed > 0}>{x.failed}</td></tr>
						{/each}
					</tbody>
				</table>
			</div>
		{/if}
	</section>
	<section class="card rp-card">
		<div class="rp-h"><h2 class="cap">Conversas no WhatsApp</h2><a class="btn sm" href="/conversas">Abrir conversas</a></div>
		<div class="ib">
			<div><small class="sec">Conversas com mensagem recebida</small><b>{r.inbox.conversations}</b></div>
			<div><small class="sec">Mensagens recebidas</small><b>{r.inbox.received}</b></div>
			<div><small class="sec">Respostas da equipe</small><b>{r.inbox.replies}</b></div>
			<div><small class="sec">Tempo médio até responder</small><b>{mins(r.inbox.avg_response_min)}</b></div>
		</div>
	</section>
{/if}

<style>
	.rp-card { padding: 16px; margin-bottom: 16px; }
	.rp-h { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 12px; }
	.rp-h h2 { margin: 0; }
	.rp-empty { margin: 6px 0; font-size: 14px; }
	.rp-tbl tbody tr { cursor: default; }
	.rp-scroll { overflow-x: auto; }
	.neg { color: var(--danger); }
	.ib { display: grid; grid-template-columns: repeat(auto-fit, minmax(160px, 1fr)); gap: 12px; }
	.ib div { display: grid; gap: 4px; }
	.ib b { font-size: 22px; font-variant-numeric: tabular-nums; }
</style>
