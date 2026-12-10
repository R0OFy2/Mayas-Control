<script lang="ts">
	// Retrospectiva anual do salão (RL-08).
	import { ApiError, get, post } from '#lib/api/client.ts';
	import type { RetroView } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Retro from '#lib/reports/Retro.svelte';

	let data = $state<RetroView | null>(null);
	let failed = $state('');
	let year = $state<number | null>(null);
	async function load() {
		try {
			data = await get<RetroView>(`/reports/retrospective${year ? `?year=${year}` : ''}`);
			year = data.year;
			failed = '';
		} catch (x) {
			failed = x instanceof ApiError && x.status === 403 ? 'A retrospectiva mostra os números do salão todo. Seu perfil vê só os seus atendimentos.' : 'Não foi possível montar a retrospectiva.';
		}
	}
	load();

	let shareOpen = $state(false);
	let showMoney = $state(false);
	let link = $state('');
	let busy = $state(false);
	async function share() {
		if (!data) return;
		busy = true;
		try {
			const r = await post<{ path: string }>('/reports/retrospective/share', { year: data.year, show_money: showMoney });
			link = location.origin + r.path;
		} catch (x) {
			toasts.error(x);
		} finally {
			busy = false;
		}
	}
	const empty = $derived(!!data && data.cards.length <= 2);
</script>

<Page title="Retrospectiva" subtitle={data ? `${data.year}${data.partial ? ' até agora' : ''}` : ''}>
	{#snippet actions()}
		<span class="sp"></span>
		<a class="btn" href="/relatorios"><Icon name="l" /><span class="opt">Relatórios</span></a>
		{#if data && data.years.length > 1}
			<select class="inp" style="width:auto" aria-label="Ano" bind:value={year} onchange={load}>
				{#each data.years as y (y)}<option value={y}>{y}</option>{/each}
			</select>
		{/if}
		{#if data?.can_share && !empty}<button class="btn pri" onclick={() => { link = ''; shareOpen = true; }}><Icon name="link" />Compartilhar</button>{/if}
	{/snippet}
	{#if failed}
		<Empty text={failed}><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
	{:else if !data}
		<div class="skeleton" style="height:520px;max-width:420px;margin:0 auto"></div>
	{:else}
		{#if empty}<p class="sec" style="text-align:center">Ainda não há comandas fechadas em {data.year}. A retrospectiva vai se enchendo com o movimento.</p>{/if}
		<Retro {data} />
		<p class="sec rt-help">Os números vêm das comandas fechadas, da agenda e das avaliações. {data.partial ? 'O ano está em andamento: a comparação é com o mesmo período do ano passado.' : ''}</p>
	{/if}
</Page>

<Inspector bind:open={shareOpen} title="Compartilhar retrospectiva" subtitle="Link público por 60 dias">
	<div class="stack">
		<p class="sec" style="margin:0">Quem tiver o link vê os cartões, sem entrar no sistema. Bom para mandar à equipe ou postar.</p>
		<label class="sw-row"><span>Mostrar valores em reais<span class="sec" style="display:block;font-size:13px">Desligado, o link mostra só atendimentos, clientes, destaques e notas.</span></span><input type="checkbox" class="sw" bind:checked={showMoney} onchange={() => (link = '')} /></label>
		{#if link}
			<div style="display:flex;gap:8px"><input class="inp" readonly value={link} aria-label="Link da retrospectiva" style="flex:1;min-width:0;margin:0" onfocus={(e) => e.currentTarget.select()} />
				<button class="btn" onclick={() => navigator.clipboard?.writeText(link).then(() => toasts.show('Link copiado'))}><Icon name="copy" />Copiar</button></div>
		{/if}
	</div>
	{#snippet footer()}
		<button class="btn" onclick={() => (shareOpen = false)}>Fechar</button>
		<button class="btn pri" disabled={busy} onclick={share}>{link ? 'Gerar outro link' : 'Gerar link'}</button>
	{/snippet}
</Inspector>

<style>
	.rt-help { text-align: center; max-width: 520px; margin: 16px auto 0; font-size: 13px; }
</style>
