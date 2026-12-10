<script lang="ts">
	// Clientes (RL-04): aniversariantes, inativas, inadimplentes, retorno e ranking.
	import { get, qs } from '#lib/api/client.ts';
	import type { ClientsReport } from '#lib/api/types.ts';
	import { brl, dateBR, phoneBR } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import { exportCsv, cents } from './exporter.ts';

	type Kind = 'birthdays' | 'inactive' | 'debtors' | 'returning' | 'ranking';
	let { from, to, canExport, onperiod }: { from: string; to: string; canExport: boolean; onperiod: (today: string) => void } = $props();
	let kind = $state<Kind>('ranking');
	let month = $state(0);
	let days = $state(90);
	let r = $state<ClientsReport | null>(null);
	let failed = $state(false);
	let seq = 0;
	async function load() {
		const n = ++seq;
		try {
			const x = await get<ClientsReport>(`/reports/clients${qs({ kind, from: from || null, to: to || null, month: month || null, days: kind === 'inactive' ? days : null })}`);
			if (n !== seq) return;
			r = x;
			failed = false;
			if (!month) month = x.month;
			onperiod(x.period.today);
		} catch {
			if (n === seq) failed = true;
		}
	}
	$effect(() => {
		void [kind, from, to, month, days];
		load();
	});
	const MONTHS = ['Janeiro', 'Fevereiro', 'Março', 'Abril', 'Maio', 'Junho', 'Julho', 'Agosto', 'Setembro', 'Outubro', 'Novembro', 'Dezembro'];
	const TITLE: Record<Kind, string> = { birthdays: 'aniversariantes', inactive: 'inativas', debtors: 'inadimplentes', returning: 'retorno', ranking: 'ranking' };
	const usesPeriod = $derived(kind === 'ranking' || kind === 'returning');
	const bday = (iso: string | null) => (iso ? `${iso.slice(8, 10)}/${iso.slice(5, 7)}` : '');
	const isNew = (f: string | null) => !!f && !!r && f.slice(0, 10) >= r.period.from;
	function exportar() {
		if (!r) return;
		exportCsv(`clientes-${TITLE[kind]}`, `clientes-${TITLE[kind]}.csv`, [
			['Cliente', 'Celular', 'Aniversário', 'Visitas', 'Primeira visita', 'Última visita', kind === 'debtors' ? 'Débito (R$)' : 'Gasto (R$)', 'Aceita promoções'],
			...r.rows.map((x) => [x.full_name, phoneBR(x.phone), bday(x.birthday), x.visits, dateBR(x.first_visit), dateBR(x.last_visit), cents(kind === 'debtors' ? x.debt_cents : x.spent_cents), x.marketing ? 'sim' : 'não'])
		], { kind, from: r.period.from, to: r.period.to, month, days });
	}
	const empty: Record<Kind, string> = {
		birthdays: 'Nenhuma cliente faz aniversário neste mês (ou a data de nascimento não está no cadastro).',
		inactive: 'Nenhuma cliente sumida há tanto tempo. Bom sinal!',
		debtors: 'Ninguém com débito em aberto.',
		returning: 'Nenhuma cliente atendida no período.',
		ranking: 'Nenhuma cliente atendida no período.'
	};
</script>

<div class="rp-bar">
	<Seg label="Relatório de clientes" bind:value={kind} options={[['ranking', 'Ranking'], ['returning', 'Retorno'], ['birthdays', 'Aniversariantes'], ['inactive', 'Inativas'], ['debtors', 'Inadimplentes']]} />
	{#if kind === 'birthdays'}
		<select class="inp" aria-label="Mês" bind:value={month}>{#each MONTHS as m, i (m)}<option value={i + 1}>{m}</option>{/each}</select>
	{:else if kind === 'inactive'}
		<select class="inp" aria-label="Sem vir há" bind:value={days}>{#each [30, 60, 90, 180, 365] as d (d)}<option value={d}>Sem vir há {d} dias</option>{/each}</select>
	{/if}
	<span class="sp"></span>
	{#if !usesPeriod}<span class="sec" style="font-size:13px">Não depende do período</span>{/if}
	{#if canExport && r?.rows.length}<button class="btn sm" onclick={exportar}><Icon name="down" />Exportar</button>{/if}
</div>

{#if failed}
	<Empty text="Não foi possível carregar o relatório."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !r || r.kind !== kind}
	<div class="skeleton" style="height:280px"></div>
{:else}
	{#if r.returning}
		{@const t = r.returning}
		<div class="kpis">
			<div class="kpi"><small>Atendidas no período</small><span class="v">{t.served}</span><small>{t.new_clients} novas · {t.returning} já eram clientes</small></div>
			<div class="kpi"><small>Taxa de retorno</small><span class="v">{t.previous_new ? `${Math.round(t.return_bp / 100)}%` : '–'}</span><small>{t.previous_new ? `${t.previous_came_back} de ${t.previous_new} novas do período anterior voltaram` : 'Sem clientes novas no período anterior'}</small></div>
		</div>
	{:else if kind === 'debtors' && r.rows.length}
		<div class="kpis"><div class="kpi"><small>Total em débito</small><span class="v neg">{brl(r.total_cents)}</span><small>{r.rows.length} {r.rows.length === 1 ? 'cliente' : 'clientes'}</small></div></div>
	{/if}
	{#if r.rows.length === 0}
		<Empty text={empty[kind]} />
	{:else}
		<div class="rp-scroll">
			<table class="tbl rp-tbl">
				<thead>
					<tr>
						{#if kind === 'ranking'}<th class="num" style="width:40px">#</th>{/if}
						<th>Cliente</th><th class="opt">Celular</th>
						{#if kind === 'birthdays'}<th>Aniversário</th>{/if}
						<th class="num">Visitas</th>
						<th class="opt">{kind === 'returning' ? 'Primeira visita' : 'Última visita'}</th>
						<th class="num">{kind === 'debtors' ? 'Débito' : usesPeriod ? 'Gasto no período' : 'Gasto total'}</th>
						{#if kind === 'birthdays' || kind === 'inactive'}<th class="opt">Promoções</th>{/if}
					</tr>
				</thead>
				<tbody>
					{#each r.rows as x, i (x.id)}
						<tr onclick={() => (location.href = `/clientes/${x.id}`)}>
							{#if kind === 'ranking'}<td class="num">{i + 1}</td>{/if}
							<td>{x.full_name}{#if kind === 'returning'}<span class="tag" style="margin-left:6px">{isNew(x.first_visit) ? 'Nova' : 'Voltou'}</span>{/if}</td>
							<td class="opt">{phoneBR(x.phone)}</td>
							{#if kind === 'birthdays'}<td>{bday(x.birthday)}</td>{/if}
							<td class="num">{x.visits}</td>
							<td class="opt">{dateBR(kind === 'returning' ? x.first_visit : x.last_visit) || '–'}</td>
							<td class="num">{brl(kind === 'debtors' ? x.debt_cents : x.spent_cents)}</td>
							{#if kind === 'birthdays' || kind === 'inactive'}<td class="opt">{x.marketing ? 'Aceita' : 'Não aceita'}</td>{/if}
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
		{#if kind === 'birthdays' || kind === 'inactive'}
			<p class="sec" style="font-size:13px">As automações de aniversário e reconquista (Marketing) mandam mensagem sozinhas para quem aceita promoções.</p>
		{/if}
	{/if}
{/if}

<style>
	.rp-bar { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; margin-bottom: 16px; }
	.rp-bar .inp { height: 32px; width: auto; padding: 0 10px; font-size: 13px; }
	.rp-scroll { overflow-x: auto; }
	.neg { color: var(--danger); }
	@media (max-width: 700px) { .opt { display: none; } }
</style>
