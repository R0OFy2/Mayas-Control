<script lang="ts">
	// Agendamentos (RL-03): todos ou excluídos, por origem e por quem criou,
	// e ocupação por profissional.
	import { get, qs } from '#lib/api/client.ts';
	import type { ApptReport, ApptStatus } from '#lib/api/types.ts';
	import { brl, dateTimeBR, hm } from '#lib/format.ts';
	import { ORIGIN, STATUS, ddmm } from '#lib/agenda/status.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import { exportCsv, cents } from './exporter.ts';

	let { from, to, canExport, onperiod }: { from: string; to: string; canExport: boolean; onperiod: (today: string) => void } = $props();
	let r = $state<ApptReport | null>(null);
	let failed = $state(false);
	let status = $state('');
	let origin = $state('');
	let creator = $state('');
	let deleted = $state(false);
	let seq = 0;
	async function load() {
		const n = ++seq;
		try {
			const x = await get<ApptReport>(`/reports/appointments${qs({ from: from || null, to: to || null, status: status || null, origin: origin || null, created_by: creator && creator !== 'client' ? creator : null, deleted: deleted ? 'true' : null })}`);
			if (n !== seq) return;
			r = x;
			failed = false;
			onperiod(x.period.today);
		} catch {
			if (n === seq) failed = true;
		}
	}
	$effect(() => {
		void [from, to, status, origin, creator, deleted];
		load();
	});
	// "A própria cliente" (sem usuário) filtra na tela.
	const rows = $derived((r?.rows ?? []).filter((x) => creator !== 'client' || x.created_by === null));
	const total = $derived((r?.by_origin ?? []).reduce((t, x) => t + x.count, 0));
	const pctOf = (n: number) => (total ? Math.round((n / total) * 100) : 0);
	const occ = (bp: number) => `${Math.round(bp / 100)}%`;
	const hours = (m: number) => `${Math.floor(m / 60)}h${m % 60 ? String(m % 60).padStart(2, '0') : ''}`;
	function exportar() {
		if (!r) return;
		exportCsv(deleted ? 'agendamentos-excluidos' : 'agendamentos', `agendamentos-${r.period.from}-a-${r.period.to}.csv`, [
			['Data', 'Hora', 'Cliente', 'Serviços', 'Profissionais', 'Status', 'Origem', 'Criado por', 'Criado em', 'Valor (R$)', 'Motivo do cancelamento', 'Excluído em'],
			...rows.map((x) => [x.day, hm(x.start_min), x.client_name ?? '', x.services, x.professionals, STATUS[x.status]?.label ?? x.status, ORIGIN[x.origin] ?? x.origin, x.created_by ?? 'Cliente', dateTimeBR(x.created_at), cents(x.price_cents), x.cancel_reason ?? '', x.deleted_at ? dateTimeBR(x.deleted_at) : ''])
		], { from: r.period.from, to: r.period.to, status, origin, deleted });
	}
</script>

{#if failed}
	<Empty text="Não foi possível carregar os agendamentos."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !r}
	<div class="skeleton" style="height:320px"></div>
{:else}
	<div class="rp-grid">
		<section class="card rp-card">
			<h2 class="cap">Ocupação por profissional</h2>
			{#if r.occupancy.length === 0}
				<p class="sec rp-empty">Nenhuma profissional com agenda.</p>
			{:else}
				<ul class="rp-occ">
					{#each r.occupancy as o (o.professional_id)}
						<li>
							<span class="grow"><b>{o.display_name}</b><small class="sec">{hours(o.busy_min)} de {hours(o.available_min)} · {o.appointments} {o.appointments === 1 ? 'agendamento' : 'agendamentos'}</small></span>
							<b class="num">{occ(o.occupancy_bp)}</b>
							<span class="prog" aria-hidden="true"><span style="width:{Math.min(100, o.occupancy_bp / 100)}%"></span></span>
						</li>
					{/each}
				</ul>
			{/if}
		</section>
		<section class="card rp-card">
			<h2 class="cap">Por origem <span class="sec">({total})</span></h2>
			{#if total === 0}
				<p class="sec rp-empty">Nenhum agendamento no período.</p>
			{:else}
				<ul class="rp-occ">
					{#each r.by_origin as o (o.key)}
						<li>
							<span class="grow">{ORIGIN[o.key] ?? o.key}</span>
							<b class="num">{o.count}</b>
							<span class="prog" aria-hidden="true"><span style="width:{pctOf(o.count)}%"></span></span>
						</li>
					{/each}
				</ul>
				<p class="sec" style="font-size:13px;margin:10px 0 0">{pctOf(r.by_origin.find((x) => x.key === 'online')?.count ?? 0)}% pela página do salão.</p>
			{/if}
		</section>
	</div>

	<section class="card rp-card">
		<div class="rp-filters">
			<select class="inp" aria-label="Status" bind:value={status}>
				<option value="">Todos os status</option>
				{#each Object.entries(STATUS) as [k, v] (k)}<option value={k}>{v.label}</option>{/each}
			</select>
			<select class="inp" aria-label="Origem" bind:value={origin}>
				<option value="">Todas as origens</option>
				{#each Object.entries(ORIGIN) as [k, v] (k)}<option value={k}>{v}</option>{/each}
			</select>
			{#if r.creators.length}
				<select class="inp" aria-label="Quem criou" bind:value={creator}>
					<option value="">Qualquer pessoa</option>
					<option value="client">A própria cliente</option>
					{#each r.creators as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
				</select>
			{/if}
			<label class="rp-chk"><input type="checkbox" bind:checked={deleted} /> Só excluídos</label>
			<span class="sp"></span>
			<span class="sec">{rows.length}{r.truncated ? '+' : ''} {rows.length === 1 ? 'agendamento' : 'agendamentos'}</span>
			{#if canExport}<button class="btn sm" onclick={exportar} disabled={!rows.length}><Icon name="down" />Exportar</button>{/if}
		</div>
		{#if rows.length === 0}
			<p class="sec rp-empty">{deleted ? 'Nenhum agendamento excluído no período.' : 'Nenhum agendamento com esses filtros.'}</p>
		{:else}
			<div class="rp-scroll">
				<table class="tbl rp-tbl">
					<thead><tr><th>Quando</th><th>Cliente</th><th>Serviços</th><th class="opt">Profissional</th><th>Status</th><th class="opt">Origem</th><th class="opt">Criado por</th><th class="num">Valor</th></tr></thead>
					<tbody>
						{#each rows as x (x.id)}
							<tr>
								<td class="num" style="text-align:left">{ddmm(x.day)} {hm(x.start_min)}</td>
								<td>{x.client_name ?? 'Sem cliente'}</td>
								<td>{x.services}{#if x.cancel_reason}<small class="sec rp-why">{x.cancel_reason}</small>{/if}</td>
								<td class="opt">{x.professionals}</td>
								<td><span class="rp-st"><i style="background:{STATUS[x.status as ApptStatus]?.color}"></i>{x.deleted_at ? 'Excluído' : (STATUS[x.status as ApptStatus]?.label ?? x.status)}</span></td>
								<td class="opt">{ORIGIN[x.origin] ?? x.origin}</td>
								<td class="opt">{x.created_by ?? 'Cliente'}</td>
								<td class="num">{brl(x.price_cents)}</td>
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
	.rp-empty { margin: 6px 0; font-size: 14px; }
	.rp-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(320px, 1fr)); gap: 16px; }
	.rp-occ { list-style: none; margin: 0; padding: 0; display: grid; gap: 10px; }
	.rp-occ li { display: grid; grid-template-columns: 1fr auto; gap: 2px 8px; align-items: center; font-size: 14px; }
	.rp-occ .grow { display: grid; }
	.rp-occ small { font-size: 12px; }
	.rp-occ .prog { grid-column: 1 / 3; margin: 0; height: 4px; }
	.num { font-variant-numeric: tabular-nums; }
	.rp-filters { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; margin-bottom: 12px; }
	.rp-filters .inp { height: 32px; width: auto; padding: 0 10px; font-size: 13px; }
	.rp-chk { display: flex; gap: 6px; align-items: center; font-size: 13px; }
	.rp-chk input { accent-color: var(--accent); }
	.rp-tbl tbody tr { cursor: default; }
	.rp-scroll { overflow-x: auto; }
	.rp-st { display: inline-flex; align-items: center; gap: 6px; white-space: nowrap; }
	.rp-st i { width: 8px; height: 8px; border-radius: 50%; }
	.rp-why { display: block; font-size: 12px; }
	@media (max-width: 700px) { .opt { display: none; } }
</style>
