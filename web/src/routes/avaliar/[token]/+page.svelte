<script lang="ts">
	// Avaliação pós-atendimento (MK-09), sem login: nota de 0 a 10 e comentário.
	import { page } from '$app/state';
	import { ApiError, get, post } from '#lib/api/client.ts';
	import { dateBR } from '#lib/format.ts';

	type Form = { salon: string; order_number: number; client_first_name: string | null; billed_at: string | null; professionals: string[]; services: string[]; answered: boolean };
	const token = page.params.token ?? '';
	let f = $state<Form | null>(null);
	let error = $state('');
	let score = $state<number | null>(null);
	let comment = $state('');
	let allow = $state(true);
	let busy = $state(false);
	let done = $state(false);

	$effect(() => {
		get<Form>(`/public/review/${encodeURIComponent(token)}`)
			.then((x) => {
				f = x;
				done = x.answered;
			})
			.catch(() => (error = 'Este link expirou ou está incompleto. Peça um novo ao salão.'));
	});
	async function send() {
		if (score === null) return;
		busy = true;
		error = '';
		try {
			await post(`/public/review/${encodeURIComponent(token)}`, { score, comment, allow_public: allow && score >= 7 });
			done = true;
		} catch (x) {
			error = x instanceof ApiError ? x.message : 'Não foi possível enviar. Tente de novo.';
		} finally {
			busy = false;
		}
	}
	const scale = Array.from({ length: 11 }, (_, i) => i);
</script>

<svelte:head><title>{f ? `Avaliar · ${f.salon}` : 'Avaliar atendimento'}</title></svelte:head>

<main class="offer card">
	{#if f && done}
		<p class="cap">{f.salon}</p>
		<h1 class="tlg" style="font-size:24px">Obrigado{f.client_first_name ? `, ${f.client_first_name}` : ''}!</h1>
		<p>Sua opinião ajuda o salão a cuidar cada vez melhor de você.</p>
	{:else if f}
		<p class="cap">{f.salon}</p>
		<h1 class="tlg" style="font-size:24px">Como foi seu atendimento?</h1>
		<p class="sec">{f.services.join(', ')}{f.professionals.length ? ` com ${f.professionals.join(' e ')}` : ''}{f.billed_at ? ` · ${dateBR(f.billed_at)}` : ''}</p>
		<form class="stack" style="margin-top:16px" onsubmit={(e) => { e.preventDefault(); send(); }}>
			<fieldset class="nps">
				<legend>De 0 a 10, quanto você recomendaria o {f.salon} a uma amiga?</legend>
				<div class="nps-row">
					{#each scale as n (n)}
						<button type="button" class:on={score === n} aria-pressed={score === n} onclick={() => (score = n)}>{n}</button>
					{/each}
				</div>
				<div class="nps-ends"><span>Nada provável</span><span>Muito provável</span></div>
			</fieldset>
			<div class="field">
				<label for="rv-c">{score !== null && score <= 6 ? 'O que podemos melhorar?' : 'Quer contar mais? (opcional)'}</label>
				<textarea id="rv-c" class="inp" rows="3" maxlength="1000" bind:value={comment}></textarea>
			</div>
			{#if score !== null && score >= 7}
				<label class="sw-row"><span>Pode mostrar meu comentário na página do salão (só o primeiro nome)</span><input type="checkbox" class="sw" bind:checked={allow} /></label>
			{/if}
			{#if error}<div class="banner err" role="alert">{error}</div>{/if}
			<button class="btn pri" disabled={busy || score === null}>Enviar avaliação</button>
		</form>
	{:else if error}
		<h1 class="tlg" style="font-size:24px">Link indisponível</h1>
		<p>{error}</p>
	{:else}
		<div class="skeleton" style="height:240px"></div>
	{/if}
</main>
