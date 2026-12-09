<script lang="ts">
	// Link da lista de espera recebido pelo WhatsApp (sem login).
	import { page } from '$app/state';
	import { ApiError, get, post } from '#lib/api/client.ts';
	import type { PublicOffer } from '#lib/api/types.ts';
	import { hm } from '#lib/format.ts';
	import { longDay } from '#lib/agenda/status.ts';

	const token = page.params.token ?? '';
	let offer = $state<PublicOffer | null>(null);
	let error = $state('');
	let busy = $state(false);

	$effect(() => {
		get<PublicOffer>(`/public/waitlist/${encodeURIComponent(token)}`)
			.then((o) => (offer = o))
			.catch(() => (error = 'Este link expirou ou já foi usado.'));
	});

	async function accept() {
		busy = true;
		try {
			offer = await post<PublicOffer>(`/public/waitlist/${encodeURIComponent(token)}`);
		} catch (e) {
			error = e instanceof ApiError ? e.message : 'Não foi possível confirmar. Tente de novo.';
			if (offer) offer.state = 'taken';
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>{offer?.salon ?? 'Horário disponível'}</title></svelte:head>

<main class="offer card">
	{#if offer}
		<p class="cap">{offer.salon}</p>
		{#if offer.state === 'open'}
			<h1 class="tlg" style="font-size:24px">Oi, {offer.client_first_name}! Abriu um horário.</h1>
			<div class="list" style="margin:16px 0">
				<div class="li"><span class="sec" style="min-width:72px">Serviço</span><b class="grow" style="text-align:right">{offer.service}</b></div>
				<div class="li"><span class="sec" style="min-width:72px">Quando</span><b class="grow" style="text-align:right">{longDay(offer.date)}, {hm(offer.start_min)}</b></div>
				<div class="li"><span class="sec" style="min-width:72px">Com</span><b class="grow" style="text-align:right">{offer.professional}</b></div>
			</div>
			<p class="sec">Vale para quem confirmar primeiro.</p>
			<button class="btn pri" style="width:100%;margin-top:12px" disabled={busy} onclick={accept}>Quero esse horário</button>
		{:else if offer.state === 'booked'}
			<h1 class="tlg" style="font-size:24px">Pronto, {offer.client_first_name}! Horário confirmado.</h1>
			<p>{offer.service}{offer.professional ? ` com ${offer.professional}` : ''}{offer.start_min ? `, ${longDay(offer.date).toLowerCase()} às ${hm(offer.start_min)}` : ''}.</p>
			<p class="sec">Se precisar mudar, fale com o salão.</p>
		{:else}
			<h1 class="tlg" style="font-size:24px">Esse horário já foi preenchido.</h1>
			<p>{error || 'Outra pessoa confirmou antes.'} Você continua na lista de espera e avisaremos no próximo horário.</p>
		{/if}
	{:else if error}
		<h1 class="tlg" style="font-size:24px">Link indisponível</h1>
		<p>{error}</p>
	{:else}
		<div class="skeleton" style="height:180px"></div>
	{/if}
</main>
