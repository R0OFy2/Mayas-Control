<script lang="ts">
	// Relatórios: financeiro, agendamentos e clientes (RL-02 a RL-04);
	// profissionais (RL-05); vendas, estoque e mensagens (RL-06); favoritos e
	// envio agendado por e-mail (RL-07).
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { del, get, post } from '#lib/api/client.ts';
	import type { ReportFavorite } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import PeriodPicker from '#lib/reports/PeriodPicker.svelte';
	import FinanceTab from '#lib/reports/FinanceTab.svelte';
	import ApptTab from '#lib/reports/ApptTab.svelte';
	import ClientsTab from '#lib/reports/ClientsTab.svelte';
	import ProsTab from '#lib/reports/ProsTab.svelte';
	import SalesTab from '#lib/reports/SalesTab.svelte';
	import StockTab from '#lib/reports/StockTab.svelte';
	import MessagesTab from '#lib/reports/MessagesTab.svelte';
	import UnitsTab from '#lib/reports/UnitsTab.svelte';
	import Schedules from '#lib/reports/Schedules.svelte';
	import { label, range, PRESETS, type Preset } from '#lib/reports/period.ts';

	type View = 'financeiro' | 'agendamentos' | 'clientes' | 'profissionais' | 'vendas' | 'estoque' | 'mensagens' | 'unidades';
	const BASE: [View, string][] = [['financeiro', 'Financeiro'], ['vendas', 'Vendas'], ['agendamentos', 'Agendamentos'], ['clientes', 'Clientes'], ['profissionais', 'Profissionais'], ['estoque', 'Estoque'], ['mensagens', 'Mensagens']];
	const ALL: [View, string][] = $derived((session.me?.units.length ?? 0) > 1 ? [...BASE, ['unidades', 'Unidades']] : BASE);
	const OWN: View[] = ['agendamentos', 'profissionais'];
	const all = $derived(session.can('reports', 'view_all'));
	const sp = page.url.searchParams;
	let view = $state<View>((sp.get('visao') as View) || 'financeiro');
	$effect(() => {
		if (!all && !OWN.includes(view)) view = 'agendamentos';
	});
	// Link do e-mail agendado traz o período (de/até).
	let from = $state(sp.get('de') ?? '');
	let to = $state(sp.get('ate') ?? '');
	let preset = $state<Preset>(sp.get('de') ? 'custom' : 'mes');
	let today = $state('');
	const onperiod = (t: string) => {
		today = t;
	};
	const canExport = $derived(session.can('reports', 'special'));
	$effect(() => {
		const u = new URL(page.url.href);
		u.searchParams.set('visao', view);
		u.searchParams.delete('de');
		u.searchParams.delete('ate');
		if (u.search !== page.url.search) goto(u.pathname + u.search, { replace: true, shallow: true });
	});
	const opts = $derived(all ? ALL : ALL.filter(([k]) => OWN.includes(k)));

	// ---- Favoritos (de cada pessoa) ----
	let favs = $state<ReportFavorite[]>([]);
	async function loadFavs() {
		try {
			favs = await get<ReportFavorite[]>('/reports/favorites');
		} catch {
			favs = [];
		}
	}
	if (session.can('reports', 'access')) loadFavs();
	const viewName = (v: string) => ALL.find(([k]) => k === v)?.[1] ?? v;
	const presetName = (p: string) => PRESETS.find(([k]) => k === p)?.[1] ?? p;
	let naming = $state<string | null>(null);
	let nameErr = $state('');
	function startFav() {
		nameErr = '';
		naming = `${viewName(view)} · ${preset === 'custom' && from ? label(from, to) : presetName(preset)}`;
	}
	async function saveFav() {
		if (naming === null) return;
		nameErr = '';
		try {
			favs = await post<ReportFavorite[]>('/reports/favorites', {
				report: view, name: naming.trim(),
				params: preset === 'custom' ? { preset, from, to } : { preset }
			});
			naming = null;
			toasts.show('Favorito salvo');
		} catch (x) {
			nameErr = x instanceof Error ? x.message : 'Não foi possível salvar.';
		}
	}
	function applyFav(f: ReportFavorite) {
		if (!opts.some(([k]) => k === f.report)) return;
		view = f.report as View;
		const p = (f.params.preset as Preset) ?? 'mes';
		preset = p;
		if (p === 'custom' && f.params.from && f.params.to) ({ from, to } = { from: f.params.from, to: f.params.to });
		else if (today) ({ from, to } = range(p, today));
		else ({ from, to } = { from: '', to: '' });
	}
	async function removeFav(f: ReportFavorite) {
		try {
			await del(`/reports/favorites/${f.id}`);
			favs = favs.filter((x) => x.id !== f.id);
			toasts.show('Favorito removido', async () => {
				favs = await post<ReportFavorite[]>('/reports/favorites', { report: f.report, name: f.name, params: f.params });
			});
		} catch (x) {
			toasts.error(x);
		}
	}
	let mailOpen = $state(false);
</script>

<Page title="Relatórios" subtitle={from ? label(from, to) : 'Este mês'}>
	{#snippet actions()}
		<span class="sp"></span>
		<PeriodPicker bind:from bind:to bind:preset {today} />
		{#if all}<a class="btn" href="/relatorios/retrospectiva" title="Os números do ano em cartões"><Icon name="gift" /><span class="opt-l">Retrospectiva</span></a>{/if}
		{#if session.can('reports', 'access')}<button class="btn" onclick={startFav} title="Salvar este relatório e período nos favoritos"><Icon name="star" /><span class="opt-l">Favoritar</span></button>{/if}
		{#if canExport && all}<button class="btn" onclick={() => (mailOpen = true)} title="Receber por e-mail toda semana ou todo mês"><Icon name="send" /><span class="opt-l">Envio por e-mail</span></button>{/if}
	{/snippet}
	{#if !session.can('reports', 'access')}
		<Empty text="Seu perfil não tem acesso aos relatórios." />
	{:else}
		<nav class="rp-tabs" aria-label="Relatório">
			{#each opts as [k, l] (k)}<button class="rp-tab" aria-pressed={view === k} onclick={() => (view = k)}>{l}</button>{/each}
		</nav>
		{#if naming !== null}
			<form class="card rp-name" onsubmit={(e) => { e.preventDefault(); saveFav(); }}>
				<label for="fav-n" class="cap">Nome do favorito</label>
				<input id="fav-n" class="inp" bind:value={naming} maxlength="60" aria-invalid={!!nameErr} />
				<button class="btn pri" type="submit">Salvar</button>
				<button class="btn" type="button" onclick={() => (naming = null)}>Cancelar</button>
				{#if nameErr}<span class="err" role="alert">{nameErr}</span>{:else}<span class="help">Guarda o relatório e o período (por exemplo, "Mês passado" continua valendo nos meses seguintes).</span>{/if}
			</form>
		{/if}
		{#if favs.length}
			<div class="rp-favs" aria-label="Favoritos">
				{#each favs as f (f.id)}
					<span class="chip" class:on={f.report === view}>
						<button class="chip-b" onclick={() => applyFav(f)} title="{viewName(f.report)} · {f.params.preset === 'custom' && f.params.from ? label(f.params.from, f.params.to ?? f.params.from) : presetName(f.params.preset ?? 'mes')}"><Icon name="star" />{f.name}</button>
						<button class="chip-x" aria-label="Remover favorito {f.name}" onclick={() => removeFav(f)}><Icon name="x" /></button>
					</span>
				{/each}
			</div>
		{/if}
		{#if view === 'financeiro'}<FinanceTab {from} {to} {canExport} {onperiod} />
		{:else if view === 'agendamentos'}<ApptTab {from} {to} {canExport} {onperiod} />
		{:else if view === 'clientes'}<ClientsTab {from} {to} {canExport} {onperiod} />
		{:else if view === 'profissionais'}<ProsTab {from} {to} {canExport} {onperiod} />
		{:else if view === 'vendas'}<SalesTab {from} {to} {canExport} {onperiod} />
		{:else if view === 'estoque'}<StockTab {from} {to} {canExport} {onperiod} />
		{:else if view === 'unidades'}<UnitsTab {from} {to} {canExport} {onperiod} />
		{:else}<MessagesTab {from} {to} {canExport} {onperiod} />{/if}
	{/if}
</Page>

{#if canExport && all}<Schedules bind:open={mailOpen} report={view} />{/if}

<style>
	.rp-tabs { display: flex; gap: 4px; overflow-x: auto; margin: 0 0 14px; padding-bottom: 2px; scrollbar-width: none; }
	.rp-tab { border: 0; background: none; font: inherit; font-size: 14px; color: var(--text2); padding: 7px 12px; border-radius: 8px; cursor: pointer; white-space: nowrap; }
	.rp-tab:hover { background: var(--fill); color: var(--text); }
	.rp-tab[aria-pressed='true'] { background: var(--fill2); color: var(--text); font-weight: 600; }
	.rp-name { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; padding: 12px 14px; margin-bottom: 14px; }
	.rp-name .inp { flex: 1; min-width: 200px; margin: 0; }
	.rp-name .help, .rp-name .err { flex-basis: 100%; font-size: 12px; }
	.rp-favs { display: flex; flex-wrap: wrap; gap: 6px; margin: 0 0 14px; }
	.chip { display: inline-flex; align-items: center; border-radius: 999px; background: var(--surface); box-shadow: 0 0 0 1px var(--sep); font-size: 13px; }
	.chip.on { box-shadow: 0 0 0 1px var(--accent); }
	.chip-b { display: inline-flex; align-items: center; gap: 6px; border: 0; background: none; font: inherit; color: var(--text); padding: 5px 4px 5px 10px; cursor: pointer; }
	.chip-b :global(.i) { width: 13px; height: 13px; color: var(--accent); }
	.chip-x { border: 0; background: none; color: var(--text2); padding: 5px 8px 5px 4px; cursor: pointer; display: inline-flex; }
	.chip-x :global(.i) { width: 12px; height: 12px; }
	@media (max-width: 720px) { .opt-l { display: none; } }
</style>
