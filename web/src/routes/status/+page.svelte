<script lang="ts">
	// Página pública de status (PL-05), sem login. Atualiza sozinha a cada minuto.
	import { get } from '#lib/api/client.ts';
	import { dateTimeBR } from '#lib/format.ts';

	type Update = { id: string; status: string; message: string; created_at: string };
	type Incident = { id: string; title: string; impact: string; status: string; components: string[]; started_at: string; resolved_at: string | null; updates: Update[] };
	type Comp = { key: string; label: string; status: string };
	type Page = { overall: string; components: Comp[]; active: Incident[]; history: Incident[] };

	let s = $state<Page | null>(null);
	let failed = $state(false);
	let checked = $state<Date | null>(null);
	async function load() {
		try {
			s = await get<Page>('/public/status');
			failed = false;
			checked = new Date();
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		load();
		const t = setInterval(load, 60_000);
		return () => clearInterval(t);
	});

	const HEALTH: Record<string, [string, string]> = {
		operational: ['Funcionando', 'var(--st-conf)'],
		maintenance: ['Em manutenção', 'var(--st-nc)'],
		degraded: ['Instável', 'var(--st-agu)'],
		outage: ['Fora do ar', 'var(--st-canc)']
	};
	const OVERALL: Record<string, string> = {
		operational: 'Todos os sistemas funcionando',
		maintenance: 'Manutenção em andamento',
		degraded: 'Parte do sistema está instável',
		outage: 'Parte do sistema está fora do ar'
	};
	const STEP: Record<string, string> = { scheduled: 'Agendada', investigating: 'Investigando', identified: 'Causa encontrada', monitoring: 'Acompanhando', resolved: 'Resolvido' };
	const IMPACT: Record<string, string> = { minor: 'Instabilidade', major: 'Fora do ar', maintenance: 'Manutenção' };
	const label = (k: string) => s?.components.find((c) => c.key === k)?.label ?? k;
	const dur = (i: Incident) => {
		if (!i.resolved_at) return '';
		const m = Math.max(1, Math.round((new Date(i.resolved_at).getTime() - new Date(i.started_at).getTime()) / 60000));
		return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${m % 60 ? `${m % 60} min` : ''}`;
	};
</script>

<svelte:head><title>Status do Mayas Control</title></svelte:head>

<div class="st">
	<header>
		<span class="mark">M</span>
		<div><b>Mayas Control</b><span>Status do sistema</span></div>
	</header>

	{#if failed && !s}
		<div class="hero card down"><i style="background:var(--st-canc)"></i><div><b>Não foi possível consultar o status</b><span>Se o sistema não abre, pode ser a sua internet ou o nosso servidor. Tente de novo em instantes.</span></div></div>
	{:else if !s}
		<div class="card skeleton" style="height:90px"></div>
	{:else}
		{@const h = HEALTH[s.overall] ?? HEALTH.operational!}
		<div class="hero card" style="--c:{h[1]}">
			<i style="background:{h[1]}"></i>
			<div><b>{OVERALL[s.overall]}</b><span>Verificado {checked ? checked.toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' }) : ''} · atualiza sozinho a cada minuto</span></div>
		</div>

		{#each s.active as i (i.id)}
			<section class="card inc" aria-label={i.title}>
				<div class="inc-h"><span class="tag"><i style="background:{i.impact === 'major' ? 'var(--st-canc)' : i.impact === 'maintenance' ? 'var(--st-nc)' : 'var(--st-agu)'}"></i>{IMPACT[i.impact]}</span><b>{i.title}</b></div>
				<div class="cap">Afeta: {i.components.map(label).join(', ')}</div>
				<ol class="tl">
					{#each i.updates as u (u.id)}<li><b>{STEP[u.status] ?? u.status}</b> · <span class="cap">{dateTimeBR(u.created_at)}</span><p>{u.message}</p></li>{/each}
				</ol>
			</section>
		{/each}

		<section class="card comps" aria-label="Partes do sistema">
			{#each s.components as c (c.key)}
				{@const ch = HEALTH[c.status] ?? HEALTH.operational!}
				<div class="comp"><span>{c.label}</span><span class="tag"><i style="background:{ch[1]}"></i>{ch[0]}</span></div>
			{/each}
		</section>

		<section aria-labelledby="h-t">
			<h2 id="h-t">Últimos 90 dias</h2>
			{#if s.history.length === 0}
				<p class="empty card">Nenhum incidente nos últimos 90 dias.</p>
			{:else}
				<div class="card">
					{#each s.history as i (i.id)}
						<details class="hist">
							<summary><span class="grow"><b>{i.title}</b><span class="cap">{dateTimeBR(i.started_at)} · {IMPACT[i.impact]} · resolvido em {dur(i)}</span></span></summary>
							<ol class="tl">{#each i.updates as u (u.id)}<li><b>{STEP[u.status] ?? u.status}</b> · <span class="cap">{dateTimeBR(u.created_at)}</span><p>{u.message}</p></li>{/each}</ol>
						</details>
					{/each}
				</div>
			{/if}
		</section>
	{/if}
	<footer class="cap">Meta de disponibilidade: 99,9% ao mês. A recepção continua registrando atendimentos sem internet e sincroniza quando a conexão volta.</footer>
</div>

<style>
	.st { max-width: 760px; margin: 0 auto; padding: 32px 16px 60px; display: grid; gap: 20px; }
	header { display: flex; align-items: center; gap: 10px; }
	header div { display: grid; }
	header span { font-size: 12px; color: var(--text2); }
	.mark { width: 34px; height: 34px; border-radius: 9px; background: var(--accent); color: var(--on-accent); display: grid; place-items: center; font-weight: 700; }
	.hero { display: flex; gap: 14px; align-items: center; justify-content: flex-start; text-align: left; padding: 20px; box-shadow: var(--shadow), inset 4px 0 0 var(--c, var(--st-conf)); }
	.hero > i { width: 14px; height: 14px; border-radius: 50%; flex: none; }
	.hero div { display: grid; gap: 2px; flex: 1; justify-items: start; }
	.hero b { font-size: 20px; }
	.hero span { font-size: 13px; color: var(--text2); }
	.inc { padding: 18px 20px; display: grid; gap: 8px; }
	.inc-h { display: flex; gap: 10px; align-items: center; flex-wrap: wrap; }
	.tl { margin: 4px 0 0; padding-left: 18px; display: grid; gap: 10px; }
	.tl p { margin: 2px 0 0; font-size: 14px; }
	.comps { display: grid; }
	.comp { display: flex; justify-content: space-between; align-items: center; gap: 12px; padding: 14px 20px; border-top: 1px solid var(--sep); }
	.comp:first-child { border-top: 0; }
	h2 { font-size: 17px; margin: 0 0 10px; }
	.hist { border-top: 1px solid var(--sep); padding: 12px 20px; }
	.hist:first-child { border-top: 0; }
	.hist summary { cursor: pointer; display: flex; }
	.hist summary .grow { display: grid; gap: 2px; }
	footer { text-align: center; }
</style>
