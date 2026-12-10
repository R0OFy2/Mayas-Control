<script lang="ts">
	// Contrato de parceria (Lei 13.352/2016, CO-09): a profissional lê o texto
	// completo e assina pelo celular, sem login. Depois de assinado, o mesmo
	// link mostra o contrato com a assinatura, pronto para imprimir.
	import { page } from '$app/state';
	import { ApiError, get, post } from '#lib/api/client.ts';
	import type { PublicContract } from '#lib/api/types.ts';
	import { dateTimeBR } from '#lib/format.ts';
	import SignaturePad from '#lib/commissions/SignaturePad.svelte';
	import Field from '#lib/ui/Field.svelte';

	const token = page.params.token ?? '';
	const url = `/public/partner-contract/${encodeURIComponent(token)}`;
	let r = $state<PublicContract | null>(null);
	let error = $state('');
	let name = $state('');
	let sig = $state('');
	let agree = $state(false);
	let busy = $state(false);
	let signErr = $state('');

	$effect(() => {
		get<PublicContract>(url)
			.then((x) => (r = x))
			.catch(() => (error = 'Este link expirou ou está incompleto. Peça um novo ao salão.'));
	});
	async function sign() {
		busy = true;
		signErr = '';
		try {
			r = await post<PublicContract>(`${url}/sign`, { name, signature: sig });
		} catch (x) {
			signErr = x instanceof ApiError ? x.message : 'Não foi possível assinar. Tente de novo.';
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>{r ? `Contrato de parceria nº ${r.number} · ${r.salon}` : 'Contrato de parceria'}</title></svelte:head>

<main class="offer card contract-page" style="max-width:720px">
	{#if r}
		<p class="cap">{r.salon}</p>
		<h1 class="tlg" style="font-size:24px">Contrato de parceria nº {r.number}</h1>
		<p class="sec">{r.professional_name}</p>
		{#if r.status === 'terminated'}<div class="banner warn" role="status">Este contrato foi encerrado pelo salão.</div>{/if}

		<article class="contract-body">{r.body}</article>

		{#if r.signed_at}
			<div class="card" style="padding:12px 16px">
				{#if r.signature}<svg class="sig-view" viewBox="0 0 600 200" aria-label="Assinatura"><path d={r.signature} /></svg>{/if}
				<p style="margin:4px 0">Assinado por <b>{r.signer_name}</b> em {dateTimeBR(r.signed_at)}.</p>
				<p class="hash">Código do documento: {r.body_hash}</p>
			</div>
			<button class="btn noprint" style="margin-top:12px" onclick={() => window.print()}>Imprimir ou salvar PDF</button>
		{:else if r.status === 'sent'}
			<form class="stack noprint" onsubmit={(e) => { e.preventDefault(); sign(); }}>
				<p>Leia o contrato inteiro. A lei pede que ele seja homologado pelo sindicato da categoria; o salão cuida disso depois da sua assinatura.</p>
				<Field label="Seu nome completo" id="ct-n"><input id="ct-n" class="inp" bind:value={name} autocomplete="name" /></Field>
				<SignaturePad bind:value={sig} disabled={busy} />
				<label class="row-flex"><input type="checkbox" bind:checked={agree} />Li e concordo com todas as cláusulas.</label>
				{#if signErr}<div class="banner err" role="alert">{signErr}</div>{/if}
				<div><button class="btn pri" disabled={busy || !sig || !agree || name.trim().length < 3}>Assinar contrato</button></div>
				<p class="help">Guardamos seu nome, a assinatura, a data, o endereço de rede e um código que identifica este texto. Se o texto mudar, o código muda.</p>
			</form>
		{/if}
	{:else if error}
		<h1 class="tlg" style="font-size:24px">Contrato indisponível</h1>
		<p>{error}</p>
	{:else}
		<div class="skeleton" style="height:320px"></div>
	{/if}
</main>

<style>
	.contract-body { white-space: pre-wrap; font-size: 14px; line-height: 1.6; margin: 16px 0; padding: 16px; border: 1px solid var(--sep); border-radius: 12px; max-height: 60vh; overflow: auto; }
	@media print {
		.contract-body { max-height: none; overflow: visible; border: 0; padding: 0; }
		:global(.noprint) { display: none !important; }
	}
</style>
