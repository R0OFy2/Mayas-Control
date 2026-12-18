<script lang="ts">
	// Termo de uso de imagem (CL-04): a cliente lê, escolhe o alcance e
	// assina no celular dela ou no tablet do salão, sem login.
	import { page } from '$app/state';
	import { ApiError, get, post } from '#lib/api/client.ts';
	import type { PublicTerm, SignedTerm } from '#lib/api/types.ts';
	import { dateTimeBR } from '#lib/format.ts';
	import SignaturePad from '#lib/commissions/SignaturePad.svelte';
	import Field from '#lib/ui/Field.svelte';

	const token = page.params.token ?? '';
	const url = `/public/image-term/${encodeURIComponent(token)}`;
	let t = $state<PublicTerm | null>(null);
	let done = $state<SignedTerm | null>(null);
	let error = $state('');
	let scope = $state<'internal' | 'social'>('internal');
	let name = $state('');
	let sig = $state('');
	let busy = $state(false);
	let signErr = $state('');

	$effect(() => {
		get<PublicTerm>(url)
			.then((x) => (t = x))
			.catch(() => (error = 'Este link expirou, já foi usado ou está incompleto. Peça um novo ao salão.'));
	});
	const text = $derived(t?.options.find((o) => o.scope === scope)?.text ?? '');
	async function sign() {
		busy = true;
		signErr = '';
		try {
			done = await post<SignedTerm>(url, { scope, name, signature: sig });
		} catch (x) {
			signErr = x instanceof ApiError ? x.message : 'Não foi possível assinar. Tente de novo.';
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>{t ? `Uso de imagem · ${t.salon}` : 'Termo de uso de imagem'}</title></svelte:head>

<main class="offer card" style="max-width:560px">
	{#if done}
		<p class="cap">{done.salon}</p>
		<h1 class="tlg" style="font-size:24px">Pronto, obrigada!</h1>
		<p>Sua autorização foi registrada em {dateTimeBR(done.signed_at)}. Você pode cancelar quando quiser, é só falar com o salão.</p>
		<div class="card" style="padding:12px 16px;margin:12px 0">
			<p style="margin:0 0 6px">{done.term_text}</p>
			<p class="sec" style="margin:0">Assinado por <b>{done.signer_name}</b></p>
			<p class="hash">Código do documento: {done.term_hash}</p>
		</div>
		<button class="btn" onclick={() => window.print()}>Imprimir ou salvar PDF</button>
	{:else if t}
		<p class="cap">{t.salon}</p>
		<h1 class="tlg" style="font-size:24px">Oi, {t.client_first_name}! Podemos fotografar seu antes e depois?</h1>
		<p class="sec">As fotos ajudam a acompanhar o resultado dos seus procedimentos. Escolha até onde elas podem ir.</p>
		<form class="stack" onsubmit={(e) => { e.preventDefault(); sign(); }}>
			<div class="opts" role="radiogroup" aria-label="Alcance da autorização">
				{#each t.options as o (o.scope)}
					<label class="card opt" class:on={scope === o.scope}>
						<input type="radio" name="scope" value={o.scope} bind:group={scope} />
						<b>{o.title}</b>
						<span class="sec">{o.scope === 'internal' ? 'Só a equipe vê, no seu histórico.' : 'Também pode aparecer nas redes e materiais do salão.'}</span>
					</label>
				{/each}
			</div>
			<div class="note term">{text}</div>
			<Field label="Seu nome completo" id="tm-n"><input id="tm-n" class="inp" bind:value={name} autocomplete="name" /></Field>
			<SignaturePad bind:value={sig} disabled={busy} />
			{#if signErr}<div class="banner err" role="alert">{signErr}</div>{/if}
			<div><button class="btn pri" disabled={busy || !sig || name.trim().length < 3}>Assinar autorização</button></div>
			<p class="help">Guardamos seu nome, a assinatura, a data, o endereço de rede e um código que identifica este texto. Se não quiser autorizar, basta fechar esta página.</p>
		</form>
	{:else if error}
		<h1 class="tlg" style="font-size:24px">Link indisponível</h1>
		<p>{error}</p>
	{:else}
		<div class="skeleton" style="height:240px"></div>
	{/if}
</main>

<style>
	.opts { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
	.opt { display: grid; gap: 4px; padding: 12px 14px; cursor: pointer; border: 1.5px solid var(--sep); }
	.opt.on { border-color: var(--accent); }
	.opt input { position: absolute; opacity: 0; pointer-events: none; }
	.opt:has(input:focus-visible) { outline: 2px solid var(--accent); outline-offset: 2px; }
	.term { font-size: 14px; line-height: 1.5; }
	@media (max-width: 480px) { .opts { grid-template-columns: 1fr; } }
</style>
