<script lang="ts">
	// Link do lembrete (MK-04), sem login: confirmar, pedir para remarcar ou
	// cancelar com 1 toque.
	import { page } from '$app/state';
	import { ApiError, get, post } from '#lib/api/client.ts';
	import type { PaymentView } from '#lib/api/types.ts';
	import { brl, timeBR } from '#lib/format.ts';

	type Item = { service: string; professional: string; local_date: string; local_time: string; starts_at: string; ends_at: string };
	type Appt = {
		salon: string; client_first_name: string; status: string; items: Item[];
		can_confirm: boolean; can_cancel: boolean; cancel_hours: number; reschedule_requested: boolean;
		payment: PaymentView | null;
	};
	const token = page.params.token ?? '';
	let a = $state<Appt | null>(null);
	let error = $state('');
	let busy = $state(false);
	let asking = $state(false);
	let last = $state<'' | 'confirm' | 'cancel' | 'reschedule' | 'simulate_payment'>('');
	const fresh = page.url.searchParams.get('novo') === '1';
	let copied = $state(false);

	$effect(() => {
		get<Appt>(`/public/appointment/${encodeURIComponent(token)}`)
			.then((x) => (a = x))
			.catch(() => (error = 'Este link expirou ou está incompleto. Fale com o salão.'));
	});
	async function act(action: 'confirm' | 'cancel' | 'reschedule' | 'simulate_payment') {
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
	async function copyPix() {
		if (!a?.payment?.pix_payload) return;
		try {
			await navigator.clipboard.writeText(a.payment.pix_payload);
			copied = true;
			setTimeout(() => (copied = false), 2500);
		} catch {
			/* o código continua visível para copiar à mão */
		}
	}
	// Pix pago pelo banco: confere sozinho a cada 5 s enquanto a página está aberta.
	$effect(() => {
		if (a?.payment?.status !== 'pending') return;
		const t = setInterval(async () => {
			try {
				a = await get<Appt>(`/public/appointment/${encodeURIComponent(token)}`);
			} catch {
				/* tenta de novo no próximo ciclo */
			}
		}, 5000);
		return () => clearInterval(t);
	});
	const pending = $derived(a?.payment?.status === 'pending');
	const open = $derived(a ? ['unconfirmed', 'confirmed'].includes(a.status) : false);
	const first = $derived(a?.items[0]);
</script>

<svelte:head><title>{a ? `Seu horário · ${a.salon}` : 'Seu horário'}</title></svelte:head>

<main class="offer card">
	{#if a && first}
		<p class="cap">{a.salon}</p>
		{#if a.status === 'cancelled'}
			<h1 class="tlg" style="font-size:24px">Horário cancelado</h1>
			<p>{a.payment?.status === 'expired' ? 'O sinal não foi pago no prazo e o horário foi liberado. Você pode marcar de novo quando quiser.' : last === 'cancel' ? `Pronto, ${a.client_first_name || 'tudo certo'}! Cancelamos seu horário. Quando quiser, é só marcar de novo.` : 'Este horário foi cancelado.'}</p>
		{:else if !open}
			<h1 class="tlg" style="font-size:24px">Até já!</h1>
			<p>Este horário já está em andamento ou foi concluído.</p>
		{:else}
			<h1 class="tlg" style="font-size:24px">
				{#if a.status === 'confirmed'}{fresh || last === 'simulate_payment' ? 'Reserva confirmada!' : 'Horário confirmado'}{:else if pending}Falta pouco{a.client_first_name ? `, ${a.client_first_name}` : ''}!{:else if fresh}Reserva feita{a.client_first_name ? `, ${a.client_first_name}` : ''}!{:else}Oi{a.client_first_name ? `, ${a.client_first_name}` : ''}! Confirma seu horário?{/if}
			</h1>
			<div class="appt-when">
				<span class="appt-day">{first.local_date}</span>
				<span class="appt-time">{first.local_time}</span>
			</div>
			<ul class="appt-items">
				{#each a.items as it, i (i)}<li><b>{it.service}</b>{' '}<span class="sec">com {it.professional} · {it.local_time}</span></li>{/each}
			</ul>
			{#if a.payment}
				{@const pay = a.payment}
				{#if pay.status === 'pending'}
					<section class="pay" aria-label="Pagamento do sinal">
						<p class="pay-h"><b>Pague o sinal de {brl(pay.amount_cents)}</b> até {timeBR(pay.expires_at)} para garantir o horário. Depois disso ele é liberado.</p>
						{#if pay.method === 'pix'}
							{#if pay.qr_svg}<div class="pay-qr" aria-label="QR Code do Pix">{@html pay.qr_svg}</div>{/if}
							{#if pay.pix_payload}
								<label class="cap" for="pix-cc">Pix copia e cola</label>
								<div class="pay-cc"><input id="pix-cc" class="inp" readonly value={pay.pix_payload} onfocus={(e) => e.currentTarget.select()} /><button class="btn" onclick={copyPix}>{copied ? 'Copiado' : 'Copiar'}</button></div>
							{/if}
							<p class="sec" style="font-size:13px">Assim que o banco confirmar, esta página atualiza sozinha.</p>
						{:else if pay.checkout_url}
							<a class="btn pri lg" href={pay.checkout_url} rel="noopener">Pagar com cartão</a>
						{/if}
						{#if pay.simulated}
							<button class="btn lg" disabled={busy} onclick={() => act('simulate_payment')}>Pagar (simulado)</button>
							<p class="sec" style="font-size:12px">Modo de teste: o salão ainda não conectou {pay.method === 'pix' ? 'um banco' : 'uma maquininha online'}. O botão faz de conta que o pagamento caiu.</p>
						{/if}
					</section>
				{:else if pay.status === 'paid'}
					<div class="banner" role="status" style="border:0;border-radius:10px;margin-bottom:8px">Sinal de {brl(pay.amount_cents)} pago. Ele vira crédito para usar no dia.</div>
				{/if}
			{/if}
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
					{#if !a.reschedule_requested && !pending}<button class="btn lg" disabled={busy} onclick={() => act('reschedule')}>Preciso remarcar</button>{/if}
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
	.pay { display: grid; gap: 8px; padding: 14px; border-radius: 12px; background: var(--fill); margin-bottom: 12px; }
	.pay p { margin: 0; }
	.pay-qr { width: 200px; max-width: 100%; margin: 4px auto; background: #fff; padding: 8px; border-radius: 8px; }
	.pay-qr :global(svg) { width: 100%; height: auto; display: block; }
	.pay-cc { display: flex; gap: 6px; }
	.pay-cc input { font-family: ui-monospace, monospace; font-size: 12px; min-width: 0; }
</style>
