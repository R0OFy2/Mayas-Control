<script lang="ts">
	// Retrospectiva anual compartilhada pelo salão (RL-08), sem login.
	import { page } from '$app/state';
	import { get } from '#lib/api/client.ts';
	import type { RetroView } from '#lib/api/types.ts';
	import Retro from '#lib/reports/Retro.svelte';

	const token = page.params.token ?? '';
	let data = $state<RetroView | null>(null);
	let error = $state('');
	$effect(() => {
		get<RetroView>(`/public/retrospective/${encodeURIComponent(token)}`)
			.then((x) => (data = x))
			.catch(() => (error = 'Este link expirou ou está incompleto. Peça um novo ao salão.'));
	});
</script>

<svelte:head><title>{data ? `Retrospectiva ${data.year} · ${data.salon}` : 'Retrospectiva'}</title></svelte:head>

<main class="pub">
	{#if error}
		<p class="sec" role="alert" style="text-align:center">{error}</p>
	{:else if !data}
		<div class="skeleton" style="height:520px;max-width:420px;margin:0 auto"></div>
	{:else}
		<Retro {data} />
		<p class="sec" style="text-align:center;font-size:13px;margin-top:16px">Feito com Mayas Control</p>
	{/if}
</main>

<style>
	.pub { min-height: 100dvh; padding: 32px 16px; display: grid; align-content: center; background: var(--bg, var(--surface)); }
</style>
