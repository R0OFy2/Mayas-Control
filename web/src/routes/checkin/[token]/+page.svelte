<script lang="ts">
	// Check-in pelo QR da recepção (AG-14): a cliente digita o celular e a
	// profissional recebe o aviso. Sem login.
	import { page } from '$app/state';
	import { ApiError, get, post } from '#lib/api/client.ts';
	import { hm } from '#lib/format.ts';

	const token = page.params.token ?? '';
	let salon = $state('');
	let broken = $state(false);
	let phone = $state('');
	let busy = $state(false);
	let error = $state('');
	let done = $state<{ first_name: string; starts: number[]; already: boolean } | null>(null);

	$effect(() => {
		get<{ salon: string }>(`/public/checkin/${encodeURIComponent(token)}`)
			.then((r) => (salon = r.salon))
			.catch(() => (broken = true));
	});
	function mask(v: string) {
		const d = v.replace(/\D/g, '').slice(0, 11);
		if (d.length <= 2) return d;
		if (d.length <= 7) return `(${d.slice(0, 2)}) ${d.slice(2)}`;
		return `(${d.slice(0, 2)}) ${d.slice(2, d.length - 4)}-${d.slice(-4)}`;
	}
	async function send(e: Event) {
		e.preventDefault();
		busy = true;
		error = '';
		try {
			done = await post(`/public/checkin/${encodeURIComponent(token)}`, { phone });
		} catch (x) {
			error = x instanceof ApiError ? (x.status === 429 ? 'Muitas tentativas. Fale com a recepção.' : x.message) : 'Sem conexão. Tente de novo.';
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>Check-in{salon ? ` · ${salon}` : ''}</title></svelte:head>

<main class="offer card ck">
	{#if broken}
		<h1 class="tlg" style="font-size:22px">Link de check-in inválido</h1>
		<p class="sec">Este QR não vale mais. Avise a recepção que você chegou.</p>
	{:else if done}
		<p class="cap">{salon}</p>
		<div class="ok" aria-hidden="true">✓</div>
		<h1 class="tlg" style="font-size:24px">{done.already ? `Já registramos sua chegada, ${done.first_name}.` : `Pronto, ${done.first_name}!`}</h1>
		<p class="sec">
			{done.already ? 'Fique à vontade, já vamos te chamar.' : `Avisamos sua profissional que você chegou${done.starts.length ? ` para o horário das ${done.starts.map(hm).join(' e ')}` : ''}. Fique à vontade.`}
		</p>
	{:else}
		<p class="cap">{salon || ' '}</p>
		<h1 class="tlg" style="font-size:24px">Chegou? Faça seu check-in</h1>
		<p class="sec">Digite o celular do seu cadastro. A gente avisa a profissional na hora.</p>
		<form class="stack" onsubmit={send}>
			<label class="cap" for="ck-phone">Celular com DDD</label>
			<input id="ck-phone" class="inp lg-inp" type="tel" inputmode="numeric" autocomplete="tel" required placeholder="(11) 98888-7777"
				value={phone} oninput={(e) => (phone = mask(e.currentTarget.value))} />
			{#if error}<div class="banner err" role="alert">{error}</div>{/if}
			<button class="btn pri lg" disabled={busy || phone.replace(/\D/g, '').length < 10}>Cheguei</button>
		</form>
		<p class="sec" style="font-size:12px">Usamos o número só para achar seu horário de hoje.</p>
	{/if}
</main>

<style>
	.ck { display: grid; gap: 12px; text-align: center; }
	.ck form { text-align: left; }
	.lg-inp { font-size: 20px; padding: 12px 14px; text-align: center; letter-spacing: 0.02em; }
	.ok { width: 64px; height: 64px; margin: 4px auto; border-radius: 50%; display: grid; place-items: center; font-size: 32px; background: var(--st-conf); color: #fff; }
</style>
