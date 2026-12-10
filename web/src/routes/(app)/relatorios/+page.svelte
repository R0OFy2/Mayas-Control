<script lang="ts">
	// Relatórios (RL-02 a RL-04): financeiro, agendamentos e clientes.
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { session } from '#lib/stores/session.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import PeriodPicker from '#lib/reports/PeriodPicker.svelte';
	import FinanceTab from '#lib/reports/FinanceTab.svelte';
	import ApptTab from '#lib/reports/ApptTab.svelte';
	import ClientsTab from '#lib/reports/ClientsTab.svelte';
	import { label } from '#lib/reports/period.ts';

	type View = 'financeiro' | 'agendamentos' | 'clientes';
	const all = $derived(session.can('reports', 'view_all'));
	let view = $state<View>((page.url.searchParams.get('visao') as View) || 'financeiro');
	$effect(() => {
		if (!all && view !== 'agendamentos') view = 'agendamentos';
	});
	let from = $state('');
	let to = $state('');
	let today = $state('');
	const onperiod = (t: string) => {
		today = t;
	};
	const canExport = $derived(session.can('reports', 'special'));
	$effect(() => {
		const u = new URL(page.url.href);
		u.searchParams.set('visao', view);
		if (u.search !== page.url.search) goto(u.pathname + u.search, { replace: true, shallow: true });
	});
	const opts = $derived<[View, string][]>(all ? [['financeiro', 'Financeiro'], ['agendamentos', 'Agendamentos'], ['clientes', 'Clientes']] : [['agendamentos', 'Agendamentos']]);
</script>

<Page title="Relatórios" subtitle={from ? label(from, to) : 'Este mês'}>
	{#snippet actions()}
		<span class="sp"></span>
		<Seg label="Relatório" bind:value={view} options={opts} />
		<PeriodPicker bind:from bind:to {today} />
	{/snippet}
	{#if !session.can('reports', 'access')}
		<Empty text="Seu perfil não tem acesso aos relatórios." />
	{:else if view === 'financeiro'}<FinanceTab {from} {to} {canExport} {onperiod} />
	{:else if view === 'agendamentos'}<ApptTab {from} {to} {canExport} {onperiod} />
	{:else}<ClientsTab {from} {to} {canExport} {onperiod} />{/if}
</Page>
