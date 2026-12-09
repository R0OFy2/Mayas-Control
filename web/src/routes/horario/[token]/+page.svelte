<script lang="ts">
	// Link do lembrete (MK-04), sem login: confirmar, pedir para remarcar ou
	// cancelar com 1 toque.
	import { page } from '$app/state';
	import { ApiError, get, post } from '#lib/api/client.ts';

	type Item = { service: string; professional: string; local_date: string; local_time: string; starts_at: string; ends_at: string };
	type Appt = {
		salon: string; client_first_name: string; status: string; items: Item[];
		can_confirm: boolean; can_cancel: boolean; cancel_hours: number; reschedule_requested: boolean;
	};
	const token = page.params.token ?? '';
	let a = $state<Appt | null>(null);
	let error = $state('');
	let busy = $state(false);
	let asking = $state(false);
	let last = $state<'' | 'confirm' | 'cancel' | 'reschedule'>('');

	$effect(() => {
		get<Appt>(`/public/appointment/${encodeURIComponent(token)}`)
			.then((x) => (a = x))
			.catch(() => (error = 'Este link expirou ou está incompleto. Fale com o salão.'));
	});
	async function act(action: 'confirm' | 'cancel' | 'reschedule') {
		busy = true;
		error = '';
		try {
			a = await post<Appt>(`/public/appointment/${encodeURIComponent(token)}`, { action });
			last = action;
			asking = false;
		} catch (x) {
			error = x instanceof ApiError ? x.message : 'Não foi possível concluir. Tente de novo.';
		} finally {
			busy = false;
		}
	}
	const open = $derived(a ? ['unconfirmed', 'confirmed'].includes(a.status) : false);
	const first = $derived(a?.items[0]);
</script>

<svelte:head><title>{a ? `Seu horário · ${a.salon}` : 'Seu horário'}</title></svelte:head>

<main class="offer card">
	{#if a && first}
		<p class="cap">{a.salon}</p>
		{#if a.status === 'cancelled'}
			<h1 class="tlg" style="font-size:24px">Horário cancelado</h1>
			<p>{last === 'cancel' ? `Pronto, ${a.client_first_name || 'tudo certo'}! Cancelamos seu horário. Quando quiser, é só marcar de novo.` : 'Este horário foi cancelado.'}</p>
		{:else if !open}
			<h1 class="tlg" style="font-size:24px">Até já!</h1>
			<p>Este horário já está em andamento ou foi concluído.</p>
		{:else}
			<h1 class="tlg" style="font-size:24px">
				{#if a.status === 'confirmed'}Horário confirmado{:else}Oi{a.client_first_name ? `, ${a.client_first_name}` : ''}! Confirma seu horário?{/if}
			</h1>
			<div class="appt-when">
				<span class="appt-day">{first.local_date}</span>
				<span class="appt-time">{first.local_time}</span>
			</div>
			<ul class="appt-items">
				{#each a.items as it, i (i)}<li><b>{it.service}</b>{' '}<span class="sec">com {it.professional} · {it.local_time}</span></li>{/each}
			</ul>
			{#if a.reschedule_requested}
				<div class="banner" role="status" style="border:0;border-radius:10px;margin-bottom:8px">Recebemos seu pedido para remarcar. O salão vai te chamar para combinar o novo horário.</div>
			{/if}
			{#if error}<div class="banner err" role="alert">{error}</div>{/if}
			{#if asking}
				<p>Tem certeza que quer cancelar? O horário fica livre para outra cliente.</p>
				<div class="stack">
					<button class="btn danger lg" disabled={busy} onclick={() => act('cancel')}>Sim, cancelar</button>
					<button class="btn lg" disabled={busy} onclick={() => (asking = false)}>Voltar</button>
				</div>
			{:else}
				<div class="stack">
					{#if a.can_confirm}<button class="btn pri lg" disabled={busy} onclick={() => act('confirm')}>Confirmar</button>{/if}
					{#if !a.reschedule_requested}<button class="btn lg" disabled={busy} onclick={() => act('reschedule')}>Preciso remarcar</button>{/if}
					{#if a.can_cancel}
						<button class="btn ghost lg neg" disabled={busy} onclick={() => (asking = true)}>Cancelar horário</button>
					{:else}
						<p class="sec" style="font-size:13px">Pelo link dá para cancelar até {a.cancel_hours} horas antes. Depois disso, fale com o salão.</p>
					{/if}
				</div>
			{/if}
		{/if}
	{:else if error}
		<h1 class="tlg" style="font-size:24px">Link indisponível</h1>
		<p>{error}</p>
	{:else}
		<div class="skeleton" style="height:240px"></div>
	{/if}
</main>

<style>
	.appt-when { display: flex; align-items: baseline; gap: 12px; margin: 12px 0 4px; }
	.appt-day { font-size: 17px; font-weight: 600; }
	.appt-time { font-size: 34px; font-weight: 700; letter-spacing: -0.02em; font-variant-numeric: tabular-nums; }
	.appt-items { list-style: none; padding: 0; margin: 0 0 16px; display: grid; gap: 4px; }
	.stack { display: grid; gap: 8px; }
</style>
