<script lang="ts">
	// Recibo da comanda enviado pelo WhatsApp (sem login).
	import { page } from '$app/state';
	import { get } from '#lib/api/client.ts';
	import type { PublicReceipt } from '#lib/api/types.ts';
	import { brl, dateTimeBR, qty } from '#lib/format.ts';

	const token = page.params.token ?? '';
	let r = $state<PublicReceipt | null>(null);
	let error = $state('');

	$effect(() => {
		get<PublicReceipt>(`/public/receipt/${encodeURIComponent(token)}`)
			.then((x) => (r = x))
			.catch(() => (error = 'Este recibo expirou ou o link está incompleto. Peça um novo ao salão.'));
	});
</script>

<svelte:head><title>{r ? `Recibo nº ${r.number} · ${r.salon}` : 'Recibo'}</title></svelte:head>

<main class="offer card">
	{#if r}
		<p class="cap">{r.salon}</p>
		<h1 class="tlg" style="font-size:24px">Recibo nº {r.number}</h1>
		<p class="sec">{r.client_first_name ? `${r.client_first_name} · ` : ''}{dateTimeBR(r.billed_at)}</p>
		<div class="list" style="margin:16px 0">
			{#each r.items as it, ix (ix)}
				<div class="li">
					<div class="grow">{it.description}{#if it.qty_milli !== 1000} × {qty(it.qty_milli)}{/if}<small>{it.professional ?? ''}</small></div>
					<span class="v money">{brl(it.net_cents)}</span>
				</div>
			{/each}
		</div>
		<div class="list sum">
			{#if r.discount_cents}
				<div class="li"><div class="grow">Subtotal</div><span class="v money">{brl(r.subtotal_cents)}</span></div>
				<div class="li"><div class="grow">Descontos</div><span class="v money">− {brl(r.discount_cents)}</span></div>
			{/if}
			{#if r.tip_cents}<div class="li"><div class="grow">Gorjeta</div><span class="v money">{brl(r.tip_cents)}</span></div>{/if}
			<div class="li tot"><div class="grow">Total</div><span class="v money">{brl(r.total_cents + r.tip_cents)}</span></div>
			{#each r.payments as [name, cents], ix (ix)}
				<div class="li"><div class="grow sec">{name}</div><span class="v money sec">{brl(cents)}</span></div>
			{/each}
			{#if r.change_cents}<div class="li"><div class="grow sec">Troco</div><span class="v money sec">{brl(r.change_cents)}</span></div>{/if}
			{#if r.debt_cents}<div class="li"><div class="grow">Em aberto</div><span class="v money">{brl(r.debt_cents)}</span></div>{/if}
		</div>
		<p class="sec" style="margin-top:16px">Obrigado pela visita! Este recibo não é documento fiscal.</p>
		<a class="btn pri" style="margin-top:8px" href="/avaliar/{encodeURIComponent(token)}">Avaliar o atendimento</a>
	{:else if error}
		<h1 class="tlg" style="font-size:24px">Recibo indisponível</h1>
		<p>{error}</p>
	{:else}
		<div class="skeleton" style="height:240px"></div>
	{/if}
</main>
