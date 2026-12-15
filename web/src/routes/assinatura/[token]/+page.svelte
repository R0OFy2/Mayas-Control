<script lang="ts">
	// Link da assinatura (PC-04), sem login: pagar a mensalidade por Pix,
	// cadastrar o cartão, ver o uso do mês e cancelar.
	import { page } from '$app/state';
	import { ApiError, get, post } from '#lib/api/client.ts';
	import { brl, dateBR } from '#lib/format.ts';

	type Usage = { service_id: string; service_name: string; included: number; used: number };
	type Invoice = { amount_cents: number; period_from: string; period_to: string; method: string; last_error: string | null; pix_payload: string | null; qr_svg: string | null };
	type View = {
		salon: string; client_first_name: string; plan: string; price_cents: number; status: 'pending' | 'active' | 'past_due' | 'cancelled';
		method: 'pix' | 'card'; card_last4: string | null; period_to: string | null; cancel_at_period_end: boolean; usage: Usage[];
		service_discount_bp: number; product_discount_bp: number; open_invoice: Invoice | null; pix_simulated: boolean; card_simulated: boolean;
		redirect?: string | null; message?: string | null;
	};
	const token = page.params.token ?? '';
	const url = `/public/membership/${encodeURIComponent(token)}`;
	let v = $state<View | null>(null);
	let error = $state('');
	let note = $state('');
	let busy = $state(false);
	let asking = $state(false);
	let copied = $state(false);

	$effect(() => {
		get<View>(url)
			.then((x) => (v = x))
			.catch(() => (error = 'Este link expirou ou está incompleto. Fale com o salão.'));
	});
	async function act(action: 'card' | 'pix' | 'simulate_pix' | 'cancel', decline = false) {
		busy = true;
		error = '';
		note = '';
		try {
			const r = await post<View>(url, { action, decline });
			if (r.redirect) {
				location.href = r.redirect;
				return;
			}
			v = r;
			note = r.message ?? '';
			asking = false;
		} catch (x) {
			error = x instanceof ApiError ? x.message : 'Não foi possível concluir. Tente de novo.';
		} finally {
			busy = false;
		}
	}
	async function copyPix() {
		if (!v?.open_invoice?.pix_payload) return;
		try {
			await navigator.clipboard.writeText(v.open_invoice.pix_payload);
			copied = true;
			setTimeout(() => (copied = false), 2500);
		} catch {
			/* o código continua visível para copiar à mão */
		}
	}
	// Pix pago pelo banco: confere sozinho a cada 5 s enquanto há QR na tela.
	$effect(() => {
		if (!v?.open_invoice?.pix_payload) return;
		const t = setInterval(async () => {
			try {
				v = await get<View>(url);
			} catch {
				/* tenta de novo no próximo ciclo */
			}
		}, 5000);
		return () => clearInterval(t);
	});
	const TITLE = { pending: 'Falta só o pagamento', active: 'Assinatura ativa', past_due: 'Mensalidade em atraso', cancelled: 'Assinatura cancelada' };
	const inv = $derived(v?.open_invoice ?? null);
</script>

<svelte:head><title>{v ? `Sua assinatura · ${v.salon}` : 'Sua assinatura'}</title></svelte:head>

<main class="offer card">
	{#if v}
		<p class="cap">{v.salon}</p>
		<h1 class="tlg" style="font-size:24px">{v.status === 'pending' && v.client_first_name ? `Oi, ${v.client_first_name}! ` : ''}{TITLE[v.status]}</h1>
		<p class="plan"><b>{v.plan}</b>{' '}<span class="sec">· {brl(v.price_cents)} por mês</span></p>
		{#if note}<div class="banner" role="status" style="border:0;border-radius:10px;margin-bottom:8px">{note}</div>{/if}
		{#if v.status === 'cancelled'}
			<p>Esta assinatura foi cancelada. Para voltar a assinar, fale com o salão.</p>
		{:else}
			{#if v.status === 'active' && v.period_to}
				<p class="sec" style="margin:0 0 12px">{v.cancel_at_period_end ? `Cancelamento pedido: vale até ${dateBR(v.period_to)} e não renova.` : `Renova em ${dateBR(v.period_to)}${v.method === 'card' && v.card_last4 ? ` no cartão final ${v.card_last4}` : ' por Pix'}.`}</p>
			{/if}
			{#if v.status === 'past_due'}
				<div class="banner warn" role="status" style="border-radius:10px;margin-bottom:12px">Enquanto a mensalidade não for paga, as sessões ficam suspensas.{inv?.last_error ? ` Último aviso do cartão: ${inv.last_error}.` : ''}</div>
			{/if}
			{#if v.usage.length}
				<section aria-label="Uso do mês">
					<p class="cap">Seu mês</p>
					<ul class="use">
						{#each v.usage as u (u.service_id)}
							<li><span>{u.service_name}</span><b>{u.used} de {u.included}</b><span class="meter"><i style="width:{Math.min(100, (u.used / Math.max(1, u.included)) * 100)}%"></i></span></li>
						{/each}
					</ul>
				</section>
			{/if}
			{#if v.service_discount_bp || v.product_discount_bp}
				<p class="sec" style="font-size:13px">Você ainda tem {v.service_discount_bp ? `${v.service_discount_bp / 100}% de desconto nos outros serviços` : ''}{v.service_discount_bp && v.product_discount_bp ? ' e ' : ''}{v.product_discount_bp ? `${v.product_discount_bp / 100}% nos produtos` : ''}.</p>
			{/if}
			{#if inv}
				<section class="pay" aria-label="Pagamento da mensalidade">
					<p class="pay-h"><b>Mensalidade de {brl(inv.amount_cents)}</b>{' '}<span class="sec">({dateBR(inv.period_from)} a {dateBR(inv.period_to)})</span></p>
					{#if inv.pix_payload}
						{#if inv.qr_svg}<div class="pay-qr" aria-label="QR Code do Pix">{@html inv.qr_svg}</div>{/if}
						<label class="cap" for="pix-cc">Pix copia e cola</label>
						<div class="pay-cc"><input id="pix-cc" class="inp" readonly value={inv.pix_payload} onfocus={(e) => e.currentTarget.select()} /><button class="btn" onclick={copyPix}>{copied ? 'Copiado' : 'Copiar'}</button></div>
						<p class="sec" style="font-size:13px">Assim que o banco confirmar, esta página atualiza sozinha.</p>
						{#if v.pix_simulated}
							<button class="btn lg" disabled={busy} onclick={() => act('simulate_pix')}>Pagar (simulado)</button>
						{/if}
					{:else}
						<button class="btn pri lg" disabled={busy} onclick={() => act('pix')}>Pagar com Pix</button>
					{/if}
					{#if !(v.method === 'card' && v.card_last4)}
						<button class="btn lg" disabled={busy} onclick={() => act('card')}>{v.method === 'card' ? 'Cadastrar cartão' : 'Pagar no cartão todo mês'}</button>
						{#if v.card_simulated}
							<button class="btn ghost" disabled={busy} onclick={() => act('card', true)}>Testar cartão recusado</button>
						{/if}
					{/if}
					{#if v.pix_simulated || v.card_simulated}
						<p class="sec" style="font-size:12px">Modo de teste: o salão ainda não conectou {v.card_simulated && v.pix_simulated ? 'banco nem cartão' : v.card_simulated ? 'a cobrança no cartão' : 'um banco'}. Os botões fazem de conta que o pagamento aconteceu.</p>
					{/if}
				</section>
			{:else if v.status === 'active' && v.method === 'pix' && !v.cancel_at_period_end}
				<button class="btn lg" disabled={busy} onclick={() => act('card')}>Passar a pagar no cartão</button>
			{/if}
			{#if error}<div class="banner err" role="alert">{error}</div>{/if}
			{#if !v.cancel_at_period_end}
				{#if asking}
					<p>{v.status === 'active' ? 'Tem certeza? Você continua usando até o fim do período já pago e ela não renova.' : 'Tem certeza? A assinatura é cancelada agora.'}</p>
					<div class="stack">
						<button class="btn danger lg" disabled={busy} onclick={() => act('cancel')}>Sim, cancelar</button>
						<button class="btn lg" disabled={busy} onclick={() => (asking = false)}>Voltar</button>
					</div>
				{:else}
					<button class="btn ghost lg neg" disabled={busy} onclick={() => (asking = true)}>Cancelar assinatura</button>
				{/if}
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
	.plan { margin: 4px 0 12px; }
	.stack { display: grid; gap: 8px; }
	.use { list-style: none; padding: 0; margin: 0 0 12px; display: grid; gap: 10px; }
	.use li { display: grid; grid-template-columns: 1fr auto; gap: 4px 8px; }
	.use .meter { display: block; grid-column: 1 / -1; height: 6px; border-radius: 3px; background: var(--fill); overflow: hidden; }
	.use .meter i { display: block; height: 100%; background: var(--accent); border-radius: 3px; }
	.pay { display: grid; gap: 8px; padding: 14px; border-radius: 12px; background: var(--fill); margin-bottom: 12px; }
	.pay p { margin: 0; }
	.pay-qr { width: 200px; max-width: 100%; margin: 4px auto; background: #fff; padding: 8px; border-radius: 8px; }
	.pay-qr :global(svg) { width: 100%; height: auto; display: block; }
	.pay-cc { display: flex; gap: 6px; }
	.pay-cc input { font-family: ui-monospace, monospace; font-size: 12px; min-width: 0; }
	main > .btn.lg { width: 100%; margin-bottom: 8px; }
</style>
