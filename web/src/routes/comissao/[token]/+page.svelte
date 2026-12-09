<script lang="ts">
	// Recibo de comissões enviado pelo WhatsApp: a profissional confere e
	// assina pelo celular, sem login (CO-06).
	import { page } from '$app/state';
	import { ApiError, get, post } from '#lib/api/client.ts';
	import type { PublicClosing } from '#lib/api/types.ts';
	import { brl, dateBR, dateTimeBR } from '#lib/format.ts';
	import Steps from '#lib/commissions/Steps.svelte';
	import SignaturePad from '#lib/commissions/SignaturePad.svelte';
	import Field from '#lib/ui/Field.svelte';

	const token = page.params.token ?? '';
	const url = `/public/commission-receipt/${encodeURIComponent(token)}`;
	let r = $state<PublicClosing | null>(null);
	let error = $state('');
	let name = $state('');
	let sig = $state('');
	let busy = $state(false);
	let signErr = $state('');

	$effect(() => {
		get<PublicClosing>(url)
			.then((x) => (r = x))
			.catch(() => (error = 'Este link expirou ou está incompleto. Peça um novo ao salão.'));
	});
	async function sign() {
		busy = true;
		signErr = '';
		try {
			r = await post<PublicClosing>(`${url}/sign`, { name, signature: sig });
		} catch (x) {
			signErr = x instanceof ApiError ? x.message : 'Não foi possível assinar. Tente de novo.';
		} finally {
			busy = false;
		}
	}
	const KIND: Record<string, string> = { service: 'Serviço', product: 'Produto', package: 'Venda de pacote', assistant: 'Auxiliar', tip: 'Gorjeta', bonus: 'Bonificação', deduction: 'Desconto' };
</script>

<svelte:head><title>{r ? `Comissões nº ${r.number} · ${r.salon}` : 'Recibo de comissões'}</title></svelte:head>

<main class="offer card" style="max-width:560px">
	{#if r}
		<p class="cap">{r.salon}</p>
		<h1 class="tlg" style="font-size:24px">Recibo de comissões nº {r.number}</h1>
		<p class="sec">{r.professional_name} · {dateBR(r.period_from)} a {dateBR(r.period_to)}</p>

		<div class="list sum" style="margin:16px 0">
			<div class="li"><div class="grow">Comissões e gorjetas</div><span class="v money">{brl(r.commissions_cents)}</span></div>
			{#if r.bonus_cents}<div class="li"><div class="grow">Bonificações</div><span class="v money">{brl(r.bonus_cents)}</span></div>{/if}
			{#if r.deduction_cents}<div class="li"><div class="grow">Descontos</div><span class="v money">− {brl(r.deduction_cents)}</span></div>{/if}
			{#if r.advances_cents}<div class="li"><div class="grow">Vales</div><span class="v money">− {brl(r.advances_cents)}</span></div>{/if}
			<div class="li tot"><div class="grow">Total</div><span class="v money">{brl(r.total_cents)}</span></div>
		</div>

		{#if r.advances.length}
			<h2 class="cap">Vales descontados</h2>
			<div class="list" style="margin-bottom:16px">
				{#each r.advances as a (a.id)}<div class="li"><div class="grow">{a.description}<small>{dateBR(a.competence_on)}</small></div><span class="v money">− {brl(a.amount_cents)}</span></div>{/each}
			</div>
		{/if}

		<h2 class="cap">Lançamentos</h2>
		<div style="margin-bottom:16px">
			{#each r.lines as l, ix (ix)}
				<details class="cm-line">
					<summary>
						<div class="grow">{l.description || KIND[l.kind]}<div class="sec" style="font-size:12px">{dateBR(l.date)} · {KIND[l.kind]}</div></div>
						<span class="money">{l.kind === 'deduction' ? '− ' : ''}{brl(l.amount_cents)}</span>
					</summary>
					{#if l.steps?.length}<Steps steps={l.steps} />{/if}
				</details>
			{/each}
		</div>

		{#if r.signed_at}
			<div class="card" style="padding:12px 16px">
				{#if r.signature}<svg class="sig-view" viewBox="0 0 600 200" aria-label="Assinatura"><path d={r.signature} /></svg>{/if}
				<p style="margin:4px 0">Assinado por <b>{r.signed_name}</b> em {dateTimeBR(r.signed_at)}.</p>
				<p class="hash">Código do documento: {r.content_hash}</p>
			</div>
			<button class="btn" style="margin-top:12px" onclick={() => window.print()}>Imprimir ou salvar PDF</button>
		{:else}
			<form class="stack" onsubmit={(e) => { e.preventDefault(); sign(); }}>
				<p>Confira os lançamentos acima. Ao assinar, você confirma os valores deste recibo.</p>
				<Field label="Seu nome completo" id="sg-n"><input id="sg-n" class="inp" bind:value={name} autocomplete="name" /></Field>
				<SignaturePad bind:value={sig} disabled={busy} />
				{#if signErr}<div class="banner err" role="alert">{signErr}</div>{/if}
				<div><button class="btn pri" disabled={busy || !sig || name.trim().length < 3}>Assinar recibo</button></div>
				<p class="help">Guardamos seu nome, a assinatura, a data, o endereço de rede e um código que identifica este documento.</p>
			</form>
		{/if}
	{:else if error}
		<h1 class="tlg" style="font-size:24px">Recibo indisponível</h1>
		<p>{error}</p>
	{:else}
		<div class="skeleton" style="height:240px"></div>
	{/if}
</main>
