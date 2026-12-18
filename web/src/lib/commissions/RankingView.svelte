<script lang="ts">
	// Ranking da equipe (CO-10): pódio, tabela com as quatro métricas e as
	// regras do salão. A cor nunca é a única pista: posição, setas e rótulos
	// vêm sempre em texto.
	import { ApiError, get, put, qs } from '#lib/api/client.ts';
	import type { RankMetric, RankRow, RankingView } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, pct } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';

	let { from, to, label }: { from: string; to: string; label: string } = $props();

	let r = $state<RankingView | null>(null);
	let failed = $state(false);
	async function load() {
		try {
			r = await get<RankingView>(`/team/ranking${qs({ from, to })}`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void from;
		void to;
		r = null;
		load();
	});

	const ML: Record<RankMetric, string> = { occupancy: 'Ocupação', ticket: 'Ticket médio', retention: 'Retorno', rating: 'Avaliação' };
	const ranked = $derived((r?.rows ?? []).filter((x) => x.position !== null));
	const podium = $derived(ranked.slice(0, 3));
	const others = $derived((r?.rows ?? []).filter((x) => x.position === null));
	const mine = $derived(r?.rows.find((x) => x.me) ?? null);
	const rating = (x: RankRow) => (x.rating_x100 === null ? '—' : `${(x.rating_x100 / 100).toLocaleString('pt-BR', { maximumFractionDigits: 1 })}`);
	const move = (m: number | null) => (m === null ? '' : m > 0 ? `subiu ${m}` : m < 0 ? `desceu ${-m}` : 'manteve');

	// ---- regras ----
	let open = $state(false);
	let f = $state({ occupancy: 25, ticket: 25, retention: 25, rating: 25, min_orders: 5, min_reviews: 3, show_team: false });
	let errs = $state<Record<string, string>>({});
	let busy = $state(false);
	function openRules() {
		if (!r) return;
		const s = r.settings;
		f = { ...s.weights, min_orders: s.min_orders, min_reviews: s.min_reviews, show_team: s.show_team };
		errs = {};
		open = true;
	}
	const wsum = $derived(Number(f.occupancy) + Number(f.ticket) + Number(f.retention) + Number(f.rating));
	async function save(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		errs = {};
		try {
			await put('/team/ranking/settings', {
				occupancy: Number(f.occupancy), ticket: Number(f.ticket), retention: Number(f.retention), rating: Number(f.rating),
				min_orders: Number(f.min_orders), min_reviews: Number(f.min_reviews), show_team: f.show_team
			});
			toasts.show('Regras do ranking salvas');
			open = false;
			load();
		} catch (x) {
			if (x instanceof ApiError && x.field) errs = { [x.field]: x.message };
			else errs = { form: x instanceof ApiError ? x.message : 'Não foi possível salvar.' };
		} finally {
			busy = false;
		}
	}
</script>

{#if failed}
	<Empty text="Não foi possível carregar o ranking. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !r}
	<div class="skeleton" style="height:320px"></div>
{:else}
	<div class="fin-bar">
		<span class="sec grow">{label} · {r.full ? `${ranked.length} no ranking` : r.settings.show_team ? 'Ranking da equipe' : 'Sua posição'}</span>
		{#if r.can_configure}<button class="btn" onclick={openRules}><Icon name="sliders" />Regras do ranking</button>{/if}
	</div>

	{#if !r.full && mine}
		<div class="card rk-me">
			{#if mine.position}
				<div class="rk-pos">{mine.position}º</div>
				<div class="grow"><b>Você está em {mine.position}º lugar</b><small>{mine.score} pontos{mine.movement ? ` · ${move(mine.movement)} ${Math.abs(mine.movement) === 1 ? 'posição' : 'posições'} desde o período anterior` : ''}{mine.leads.length ? ` · melhor da equipe em ${mine.leads.map((m) => ML[m].toLowerCase()).join(', ')}` : ''}</small></div>
			{:else}
				<div class="rk-pos dim">—</div>
				<div class="grow"><b>Faltam {mine.missing_orders} {mine.missing_orders === 1 ? 'comanda' : 'comandas'} para entrar no ranking</b><small>O ranking considera quem fez ao menos {r.settings.min_orders} comandas no período.</small></div>
			{/if}
		</div>
	{/if}

	{#if !ranked.length}
		<Empty text={`Ninguém fez ${r.settings.min_orders} comandas ou mais em ${label.toLowerCase()} ainda. O ranking aparece quando a equipe atingir o mínimo.`} />
	{:else}
		{#if podium.length > 1 && (r.full || r.settings.show_team)}
			<div class="rk-podium">
				{#each podium as p (p.professional_id)}
					<div class="card rk-card" class:first={p.position === 1}>
						<div class="rk-medal" aria-hidden="true">{p.position}º</div>
						<div class="rk-name"><span class="dot" style="background:{p.color}"></span>{p.display_name}{p.me ? ' (você)' : ''}</div>
						<div class="rk-score">{p.score}<small> pts</small></div>
						{#if p.movement}<div class="sec rk-mv" class:up={p.movement > 0}><Icon name={p.movement > 0 ? 'up' : 'down'} />{move(p.movement)}</div>{/if}
						{#if p.leads.length}<div class="rk-leads">{#each p.leads as m (m)}<span class="tag"><Icon name="star" />{ML[m]}</span>{/each}</div>{/if}
					</div>
				{/each}
			</div>
		{/if}

		{#if r.full || r.settings.show_team}
			<table class="tbl rk-tbl">
				<thead>
					<tr>
						<th style="width:56px">Posição</th>
						<th>Profissional</th>
						<th style="width:22%">Pontos</th>
						<th class="num opt">Ocupação</th>
						<th class="num opt">Ticket</th>
						<th class="num opt">Retorno</th>
						<th class="num opt">Avaliação</th>
					</tr>
				</thead>
				<tbody>
					{#each ranked as p (p.professional_id)}
						<tr aria-current={p.me ? 'true' : undefined}>
							<td><b>{p.position}º</b>{#if p.movement}<span class="rk-mini" class:up={p.movement > 0} title={move(p.movement)}><Icon name={p.movement > 0 ? 'up' : 'down'} />{Math.abs(p.movement)}</span>{/if}</td>
							<td><span class="dot" style="background:{p.color}"></span>{p.display_name}{p.me ? ' (você)' : ''}{#if p.orders !== null}<small class="sec"> · {p.orders} comandas</small>{/if}</td>
							<td><div class="rk-bar" role="img" aria-label="{p.score} de 1000 pontos"><i style="width:{p.score / 10}%"></i></div><span class="rk-n">{p.score}</span></td>
							<td class="num opt" class:lead={p.leads.includes('occupancy')}>{p.occupancy_bp === null ? '—' : pct(p.occupancy_bp)}</td>
							<td class="num opt money" class:lead={p.leads.includes('ticket')}>{p.ticket_cents === null ? '—' : brl(p.ticket_cents)}</td>
							<td class="num opt" class:lead={p.leads.includes('retention')}>{p.retention_bp === null ? '—' : pct(p.retention_bp)}</td>
							<td class="num opt" class:lead={p.leads.includes('rating')}>{rating(p)}{#if p.reviews}<small class="sec"> ({p.reviews})</small>{/if}</td>
						</tr>
					{/each}
				</tbody>
			</table>
			{#if others.length}
				<p class="sec" style="margin-top:10px">Fora do ranking (menos de {r.settings.min_orders} comandas): {others.map((o) => `${o.display_name}${r?.full ? `, falta${o.missing_orders === 1 ? '' : 'm'} ${o.missing_orders}` : ''}`).join(' · ')}.</p>
			{/if}
		{/if}
		<p class="help" style="margin-top:12px">
			Pontos de 0 a 1000: média ponderada de ocupação da agenda, ticket médio (comparado ao maior da equipe), clientes que voltaram e nota média das avaliações
			(pesos {r.settings.weights.occupancy}/{r.settings.weights.ticket}/{r.settings.weights.retention}/{r.settings.weights.rating}). Sem {r.settings.min_reviews} avaliações no período, a nota não pesa contra. A estrela marca quem lidera cada métrica.
		</p>
	{/if}
{/if}

<Inspector bind:open title="Regras do ranking" subtitle="Valem para todos os períodos">
	<form id="rk-f" class="stack" onsubmit={save}>
		<p class="help" style="margin:0">Quanto pesa cada métrica na pontuação. Zero tira a métrica do ranking.</p>
		<div class="grid2">
			<Field label="Ocupação da agenda" id="rk-o"><input id="rk-o" class="inp" type="number" min="0" max="100" bind:value={f.occupancy} /></Field>
			<Field label="Ticket médio" id="rk-t"><input id="rk-t" class="inp" type="number" min="0" max="100" bind:value={f.ticket} /></Field>
			<Field label="Clientes que voltaram" id="rk-r"><input id="rk-r" class="inp" type="number" min="0" max="100" bind:value={f.retention} /></Field>
			<Field label="Avaliação" id="rk-a"><input id="rk-a" class="inp" type="number" min="0" max="100" bind:value={f.rating} /></Field>
		</div>
		{#if errs.weights}<span class="err" role="alert">{errs.weights}</span>{:else if wsum > 0}<p class="sec" style="margin:0">Peso relativo: ocupação {Math.round((f.occupancy / wsum) * 100)}%, ticket {Math.round((f.ticket / wsum) * 100)}%, retorno {Math.round((f.retention / wsum) * 100)}%, avaliação {Math.round((f.rating / wsum) * 100)}%.</p>{/if}
		<div class="grid2">
			<Field label="Comandas mínimas no período" id="rk-mo" error={errs.min_orders}><input id="rk-mo" class="inp" type="number" min="0" max="500" bind:value={f.min_orders} /></Field>
			<Field label="Avaliações mínimas para a nota contar" id="rk-mr" error={errs.min_reviews}><input id="rk-mr" class="inp" type="number" min="0" max="100" bind:value={f.min_reviews} /></Field>
		</div>
		<label class="sw-row"><span>Mostrar o ranking para a equipe<small>Cada profissional vê posição e pontos das colegas, nunca os valores delas.</small></span><input type="checkbox" class="sw" bind:checked={f.show_team} /></label>
		{#if errs.form}<div class="banner err" role="alert">{errs.form}</div>{/if}
	</form>
	{#snippet footer()}
		<button class="btn" onclick={() => (open = false)}>Cancelar</button>
		<button class="btn pri" type="submit" form="rk-f" disabled={busy || wsum === 0}>Salvar regras</button>
	{/snippet}
</Inspector>

<style>
	.rk-me { display: flex; gap: 14px; align-items: center; padding: 14px var(--pad); margin-bottom: 16px; }
	.rk-me small { display: block; color: var(--text2); }
	.rk-pos { font-size: 34px; font-weight: 700; letter-spacing: -0.02em; min-width: 64px; text-align: center; }
	.rk-pos.dim { color: var(--text2); }
	.rk-podium { display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 12px; margin-bottom: 16px; }
	.rk-card { padding: 14px var(--pad); display: grid; gap: 4px; }
	.rk-card.first { box-shadow: inset 0 0 0 2px color-mix(in srgb, var(--accent) 45%, transparent); }
	.rk-medal { font-size: 13px; font-weight: 700; color: var(--accent); }
	.rk-name { font-weight: 600; display: flex; align-items: center; gap: 6px; }
	.rk-score { font-size: 30px; font-weight: 700; letter-spacing: -0.02em; font-variant-numeric: tabular-nums; }
	.rk-score small { font-size: 13px; font-weight: 500; color: var(--text2); }
	.rk-mv, .rk-mini { display: inline-flex; align-items: center; gap: 2px; font-size: 12px; }
	.rk-mv.up, .rk-mini.up { color: var(--st-conf); }
	.rk-mini { margin-left: 6px; color: var(--st-canc); }
	.rk-leads { display: flex; flex-wrap: wrap; gap: 4px; margin-top: 4px; }
	.dot { display: inline-block; width: 8px; height: 8px; border-radius: 4px; margin-right: 6px; vertical-align: middle; }
	.rk-tbl td { vertical-align: middle; }
	.rk-tbl td:first-child { white-space: nowrap; }
	.rk-bar { display: inline-block; width: calc(100% - 44px); height: 6px; border-radius: 3px; background: var(--fill); overflow: hidden; vertical-align: middle; }
	.rk-bar i { display: block; height: 100%; background: var(--accent); border-radius: 3px; }
	.rk-n { display: inline-block; width: 40px; text-align: right; font-variant-numeric: tabular-nums; font-weight: 600; }
	td.lead { font-weight: 700; }
	td.lead::after { content: ' ★'; color: var(--accent); }
</style>
