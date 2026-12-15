<script lang="ts">
	// Ficha da cliente pelo link (AN-02): responde a anamnese ou lê o termo e
	// assina no celular, sem login. Depois de assinada, o mesmo link mostra o
	// que foi assinado e oferece o PDF enquanto valer.
	import { page } from '$app/state';
	import { ApiError, get, post } from '#lib/api/client.ts';
	import type { FormAnswer, PublicClientForm } from '#lib/api/types.ts';
	import { dateTimeBR } from '#lib/format.ts';
	import SignaturePad from '#lib/commissions/SignaturePad.svelte';
	import FormFields from '#lib/forms/FormFields.svelte';
	import Field from '#lib/ui/Field.svelte';

	const token = page.params.token ?? '';
	const url = `/public/client-form/${encodeURIComponent(token)}`;
	let r = $state<PublicClientForm | null>(null);
	let error = $state('');
	let answers = $state<Record<string, FormAnswer>>({});
	let name = $state('');
	let sig = $state('');
	let agree = $state(false);
	let busy = $state(false);
	let signErr = $state('');
	let invalid = $state('');

	$effect(() => {
		get<PublicClientForm>(url)
			.then((x) => {
				r = x;
				name = x.client_name;
			})
			.catch(() => (error = 'Este link expirou ou foi cancelado. Peça um novo ao salão.'));
	});

	// Confere as obrigatórias antes de enviar, para apontar a pergunta certa.
	function firstMissing(): string {
		if (!r || r.kind !== 'anamnesis') return '';
		for (const f of r.fields) {
			if (!f.required || f.kind === 'section') continue;
			const a = answers[f.id];
			const ok = f.kind === 'yes_no' ? a?.yes != null : f.kind === 'choice' ? !!a?.choices?.length : f.kind === 'date' ? !!a?.date : !!a?.text?.trim();
			if (!ok) return f.id;
		}
		return '';
	}
	async function sign() {
		signErr = '';
		invalid = firstMissing();
		if (invalid) {
			const f = r?.fields.find((x) => x.id === invalid);
			signErr = `Responda: ${f?.label ?? 'pergunta obrigatória'}`;
			document.getElementById(`q-${invalid}`)?.scrollIntoView({ behavior: 'smooth', block: 'center' });
			return;
		}
		busy = true;
		try {
			r = await post<PublicClientForm>(`${url}/sign`, { answers, name, signature: sig });
			window.scrollTo({ top: 0, behavior: 'smooth' });
		} catch (x) {
			signErr = x instanceof ApiError ? x.message : 'Não foi possível assinar. Verifique a internet e tente de novo.';
		} finally {
			busy = false;
		}
	}
	const answered = $derived(r ? r.fields.filter((f) => f.kind !== 'section' && (answers[f.id]?.yes != null || answers[f.id]?.choices?.length || answers[f.id]?.date || answers[f.id]?.text?.trim())).length : 0);
	const total = $derived(r ? r.fields.filter((f) => f.kind !== 'section').length : 0);
</script>

<svelte:head><title>{r ? `${r.title} · ${r.salon}` : 'Ficha do salão'}</title></svelte:head>

<main class="offer card ficha" style="max-width:640px">
	{#if r}
		<p class="cap">{r.salon}</p>
		<h1 class="tlg" style="font-size:24px">{r.title}</h1>
		<p class="sec">{r.client_name}</p>

		{#if r.status === 'signed'}
			<div class="banner ok" role="status">Assinado. Obrigado! Você pode baixar uma cópia em PDF.</div>
			{#if r.body}
				<article class="doc">{r.body}</article>
			{:else}
				<dl class="qa">
					{#each r.lines as l (l.id)}
						{#if l.kind === 'section'}<dt class="sec-t">{l.label}</dt>{:else}<dt>{l.label}</dt><dd>{l.answer || 'Sem resposta'}</dd>{/if}
					{/each}
				</dl>
			{/if}
			<div class="card" style="padding:12px 16px;margin-top:14px">
				{#if r.signature}<svg class="sig-view" viewBox="0 0 600 200" aria-label="Assinatura"><path d={r.signature} /></svg>{/if}
				<p style="margin:4px 0">Assinado por <b>{r.signer_name}</b> em {dateTimeBR(r.signed_at)}.</p>
				<p class="hash">Código do documento: {r.content_hash}</p>
			</div>
			<a class="btn pri" style="margin-top:12px" href="/api{url}/pdf" target="_blank" rel="noopener">Baixar PDF</a>
		{:else}
			{#if r.kind === 'anamnesis'}
				<p>Responda com calma. Suas respostas ficam protegidas e só a equipe do salão vê.</p>
				<FormFields fields={r.fields} bind:answers {invalid} disabled={busy} />
			{:else if r.body}
				<p>Leia o documento até o fim antes de assinar.</p>
				<article class="doc">{r.body}</article>
			{/if}
			<form class="stack sign" onsubmit={(e) => { e.preventDefault(); sign(); }}>
				<h2 style="font-size:17px;margin:8px 0 0">Assinatura</h2>
				<Field label="Seu nome completo" id="fi-n"><input id="fi-n" class="inp" bind:value={name} autocomplete="name" /></Field>
				<SignaturePad bind:value={sig} disabled={busy} />
				<label class="row-flex"><input type="checkbox" bind:checked={agree} />{r.kind === 'anamnesis' ? 'Declaro que as respostas são verdadeiras e autorizo o salão a usá-las para cuidar do meu atendimento.' : 'Li e concordo com o documento acima.'}</label>
				{#if signErr}<div class="banner err" role="alert">{signErr}</div>{/if}
				<div class="row-flex">
					<button class="btn pri" disabled={busy || !sig || !agree || name.trim().length < 3}>{busy ? 'Enviando…' : 'Assinar e enviar'}</button>
					{#if r.kind === 'anamnesis'}<span class="help">{answered} de {total} respondidas</span>{/if}
				</div>
				<p class="help">Guardamos seu nome, a assinatura, a data, o endereço de rede e um código que identifica o conteúdo. Dados de saúde são guardados cifrados (LGPD).</p>
			</form>
		{/if}
	{:else if error}
		<h1 class="tlg" style="font-size:24px">Ficha indisponível</h1>
		<p>{error}</p>
	{:else}
		<div class="skeleton" style="height:320px"></div>
	{/if}
</main>

<style>
	.doc { white-space: pre-wrap; font-size: 14px; line-height: 1.6; margin: 12px 0; padding: 14px; border: 1px solid var(--sep); border-radius: 12px; }
	.sign { margin-top: 18px; padding-top: 14px; border-top: 1px solid var(--sep); }
	.qa { margin: 12px 0; display: grid; gap: 2px; }
	.qa dt { font-size: 12px; color: var(--text2); margin-top: 8px; }
	.qa dt.sec-t { font-size: 15px; font-weight: 600; color: var(--text); margin-top: 14px; }
	.qa dd { margin: 0; font-weight: 500; }
</style>
