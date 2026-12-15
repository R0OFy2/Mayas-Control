<script lang="ts">
	// Folha de pagamento (CM-02 a CM-04): gorjeta, várias formas, parcelas,
	// crédito e cashback do cliente, troco e débito.
	import { ApiError, get, post } from '#lib/api/client.ts';
	import type { FinSettings, OrderDetail, PaymentMethod, PixCharge } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, moneyInput, parseMoney } from '#lib/format.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import { devices, type Charge } from '#lib/stores/devices.svelte.ts';

	let { order, methods, open = $bindable(false), onbilled }: { order: OrderDetail; methods: PaymentMethod[]; open: boolean; onbilled: (d: OrderDetail) => void } = $props();

	type Pay = { kind: 'method' | 'credit' | 'cashback'; method?: PaymentMethod; amount: number; installments: number; payer: string; charge?: PixCharge; card?: Charge; cardError?: string };
	let pays = $state<Pay[]>([]);
	let tips = $state<Record<string, number>>({});
	let leaveDebt = $state(false);
	let sendReceipt = $state(true);
	let busy = $state(false);
	let error = $state('');

	let pixCfg = $state<FinSettings | null>(null);
	$effect(() => {
		if (open && !pixCfg) get<FinSettings>('/finance/settings').then((c) => (pixCfg = c)).catch(() => {});
	});
	// Acompanha as cobranças Pix pendentes enquanto a folha está aberta.
	$effect(() => {
		if (!open || !pays.some((p) => p.charge?.status === 'pending')) return;
		const t = setInterval(async () => {
			for (const p of pays) {
				if (p.charge?.status !== 'pending') continue;
				const c = await get<PixCharge>(`/pix/charges/${p.charge.id}`).catch(() => null);
				if (c && c.status !== p.charge.status) {
					p.charge = c;
					if (c.status === 'paid') toasts.show(`Pix de ${brl(c.amount_cents)} recebido${c.payer_name ? ` de ${c.payer_name}` : ''}`);
				}
			}
		}, 2500);
		return () => clearInterval(t);
	});
	async function makePix(p: Pay) {
		if (!p.method || p.amount <= 0) return;
		pixBusy = true;
		error = '';
		try {
			p.charge = await post<PixCharge>(`/orders/${order.id}/pix`, { method_id: p.method.id, amount_cents: p.amount });
		} catch (e) {
			error = e instanceof ApiError ? e.message : 'Não foi possível gerar o Pix.';
		} finally {
			pixBusy = false;
		}
	}
	async function simulate(p: Pay) {
		if (!p.charge) return;
		p.charge = await post<PixCharge>(`/pix/charges/${p.charge.id}/simulate`, {}).catch((e) => {
			toasts.error(e);
			return p.charge;
		});
	}
	let pixBusy = $state(false);

	// Maquininha (App Recepção): manda o valor e acompanha até aprovar.
	const isCard = (p: Pay) => p.method?.kind === 'credit' || p.method?.kind === 'debit';
	async function chargeCard(p: Pay) {
		if (!p.method || p.amount <= 0) return;
		p.cardError = '';
		try {
			p.card = await devices.charge(p.amount, p.method.kind as 'credit' | 'debit', p.installments, String(order.number));
		} catch (e) {
			p.cardError = e instanceof Error ? e.message : 'A maquininha não respondeu.';
		}
	}
	async function cancelCard(p: Pay) {
		if (!p.card) return;
		p.card = await devices.cancelCharge(p.card.id).catch(() => p.card);
	}
	$effect(() => {
		if (!open || !pays.some((p) => p.card?.status === 'pending')) return;
		const t = setInterval(async () => {
			for (const p of pays) {
				if (p.card?.status !== 'pending') continue;
				const c = await devices.chargeStatus(p.card.id).catch(() => null);
				if (!c) continue;
				p.card = c;
				if (c.status === 'approved') toasts.show(`Cartão aprovado: ${brl(c.request.amount_cents)}`);
				if (c.status === 'declined') p.cardError = `Recusado: ${c.reason ?? 'tente outro cartão'}`;
			}
		}, 1000);
		return () => clearInterval(t);
	});
	// Recusado trava o faturamento até tentar de novo ou trocar a forma.
	const cardPending = $derived(pays.some((p) => p.card?.status === 'pending' || p.card?.status === 'declined'));

	$effect(() => {
		if (open) {
			if (!devices.checked) devices.probe();
			pays = [];
			tips = {};
			leaveDebt = false;
			error = '';
			sendReceipt = !!order.client_phone;
		}
	});

	const total = $derived(order.totals?.total_cents ?? 0);
	const tipTotal = $derived(Object.values(tips).reduce((s, v) => s + (v || 0), 0));
	const due = $derived(total + tipTotal);
	const paid = $derived(pays.reduce((s, p) => s + (p.amount || 0), 0));
	const rest = $derived(due - paid);
	const hasCash = $derived(pays.some((p) => p.method?.kind === 'cash'));
	const change = $derived(rest < 0 && hasCash ? -rest : 0);
	const ok = $derived(rest === 0 || (rest < 0 && change > 0 && change <= pays.filter((p) => p.method?.kind === 'cash').reduce((s, p) => s + p.amount, 0)) || (rest > 0 && leaveDebt && !!order.client_id));
	const servicePros = $derived([...new Map(order.items.filter((i) => i.kind === 'service' && i.professional_id).map((i) => [i.professional_id!, i.professional_name ?? ''])).entries()]);
	const serviceBase = $derived(order.items.reduce((s, i, k) => (i.kind === 'service' ? s + (order.totals?.lines[k]?.net_cents ?? 0) : s), 0));
	const tipPro = $derived(servicePros[0]?.[0] ?? '');

	// Teto de uso por comanda (MK-10): o menor entre o saldo e a regra do salão.
	const cashbackMax = $derived(
		Math.max(0, Math.min(order.wallet?.cashback_cents ?? 0, order.cashback.limit_cents ?? Number.MAX_SAFE_INTEGER))
	);
	function addPay(kind: Pay['kind'], m?: PaymentMethod) {
		const left = Math.max(0, rest);
		let amount = left;
		if (kind === 'credit') amount = Math.min(left, order.wallet?.credit_cents ?? 0);
		if (kind === 'cashback') amount = Math.min(left, cashbackMax);
		pays.push({ kind, method: m, amount, installments: 1, payer: '' });
	}
	function setTip(pct: number) {
		if (!tipPro) return;
		const v = Math.round((serviceBase * pct) / 100);
		tips = v ? { [tipPro]: v } : {};
	}
	const ICON: Record<string, string> = { cash: 'cash', pix: 'pix', debit: 'card', credit: 'card', voucher: 'gift', transfer: 'send', exchange: 'repeat', other: 'wallet' };

	async function bill() {
		busy = true;
		error = '';
		try {
			const d = await post<OrderDetail>(`/orders/${order.id}/bill`, {
				version: order.version,
				tips: Object.entries(tips).filter(([, v]) => v > 0).map(([professional_id, amount_cents]) => ({ professional_id, amount_cents })),
				payments: pays.filter((p) => p.amount > 0).map((p) => ({
					kind: p.kind, method_id: p.method?.id ?? null, amount_cents: p.amount, installments: p.installments, payer_name: p.payer || null,
					pix_charge_id: p.charge?.status === 'paid' ? p.charge.id : null,
					card: p.card?.status === 'approved' ? { brand: p.card.brand ?? null, nsu: p.card.nsu ?? null, auth_code: p.card.auth_code ?? null, last4: p.card.last4 ?? null } : null
				})),
				leave_debt: leaveDebt && rest > 0,
				send_receipt: sendReceipt
			});
			open = false;
			onbilled(d);
		} catch (e) {
			error = e instanceof ApiError ? e.message : 'Não foi possível faturar. Verifique a conexão.';
		} finally {
			busy = false;
		}
	}
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="scrim" class:on={open} onclick={() => (open = false)}></div>
<div class="sheet" class:on={open} role="dialog" aria-modal="true" aria-label="Cobrar comanda nº {order.number}" inert={!open}>
	<div class="grab"></div>
	<div style="display:flex;align-items:center;justify-content:space-between">
		<span class="sec">Comanda nº {order.number}{order.client_name ? ` · ${order.client_name}` : ''}</span>
		<button class="btn icon ghost" onclick={() => (open = false)} aria-label="Fechar"><Icon name="x" /></button>
	</div>
	<div style="text-align:center;margin:8px 0 18px">
		<div class="total" style="font-size:52px">{brl(due)}</div>
		<div class="rest" class:ok style="margin-top:6px" aria-live="polite">
			{#if rest === 0 && paid}Pago integralmente{:else if change}Troco {brl(change)}{:else if rest < 0}Pagamentos passam do total{:else if paid}Falta {brl(rest)}{leaveDebt ? ' (fica em débito)' : ''}{:else}Escolha a forma de pagamento{/if}
		</div>
	</div>

	{#if tipPro}
		<div class="lh">Gorjeta para {servicePros.find((p) => p[0] === tipPro)?.[1]}, fora da comissão</div>
		<div class="tips" style="margin-bottom:18px">
			{#each [0, 10, 15, 20] as p (p)}
				{@const v = Math.round((serviceBase * p) / 100)}
				<button class="chip" aria-pressed={(tips[tipPro] ?? 0) === v} onclick={() => setTip(p)}>{p ? `${p}% · ${brl(v)}` : 'Sem gorjeta'}</button>
			{/each}
		</div>
	{/if}

	<div class="methods">
		{#each methods as m (m.id)}
			<button class="mth" onclick={() => addPay('method', m)}><Icon name={ICON[m.kind] ?? 'wallet'} />{m.name}</button>
		{/each}
		{#if order.wallet?.credit_cents}
			<button class="mth" onclick={() => addPay('credit')}><Icon name="wallet" />Crédito {brl(order.wallet.credit_cents)}</button>
		{/if}
		{#if order.wallet?.cashback_cents}
			<button class="mth" disabled={!cashbackMax} title={order.cashback.limit_cents === 0 ? `Cashback só em comandas a partir de ${brl(order.cashback.min_order_cents)}` : ''}
				onclick={() => addPay('cashback')}><Icon name="gift" />Cashback {brl(cashbackMax)}</button>
		{/if}
	</div>
	{#if order.wallet?.cashback_cents && order.cashback.limit_cents !== null && cashbackMax < order.wallet.cashback_cents}
		<p class="sec cb-note">Saldo de cashback: {brl(order.wallet.cashback_cents)}. {order.cashback.limit_cents === 0 ? `Pode ser usado em comandas a partir de ${brl(order.cashback.min_order_cents)}.` : `Nesta comanda dá para usar até ${brl(order.cashback.limit_cents)}.`}</p>
	{/if}

	{#if pays.length}
		<div class="list" style="margin-top:14px;background:var(--fill)">
			{#each pays as p, ix (ix)}
				<div class="li pl">
					<span class="grow">
						{p.kind === 'method' ? p.method?.name : p.kind === 'credit' ? 'Crédito do cliente' : 'Cashback'}
						{#if pays.length > 1}<input class="inp" style="width:100%;margin-top:4px;text-align:left" placeholder="Quem pagou (opcional)" bind:value={p.payer} aria-label="Quem pagou" />{/if}
					</span>
					{#if p.method && p.method.max_installments > 1}
						<select class="inp" bind:value={p.installments} aria-label="Parcelas">
							{#each Array.from({ length: p.method.max_installments }, (_, k) => k + 1) as n (n)}<option value={n}>{n}×</option>{/each}
						</select>
					{/if}
					<input
						class="inp"
						inputmode="decimal"
						aria-label="Valor"
						disabled={(!!p.charge && p.charge.status !== 'expired') || p.card?.status === 'pending' || p.card?.status === 'approved'}
						value={moneyInput(p.amount)}
						onchange={(e) => {
							p.amount = Math.max(0, parseMoney(e.currentTarget.value) ?? 0);
							e.currentTarget.value = moneyInput(p.amount);
						}}
					/>
					<button class="btn icon ghost" onclick={() => pays.splice(ix, 1)} aria-label="Remover forma" disabled={p.charge?.status === 'paid' || p.card?.status === 'pending' || p.card?.status === 'approved'}><Icon name="x" /></button>
				</div>
				{#if isCard(p) && devices.terminal}
					<div class="li" style="display:block">
						{#if !p.card || p.card.status === 'declined' || p.card.status === 'cancelled'}
							<button class="btn" disabled={p.amount <= 0} onclick={() => chargeCard(p)}><Icon name="card" />{p.card ? 'Tentar de novo na maquininha' : 'Cobrar na maquininha'}</button>
							{#if p.cardError}<span class="err" role="alert" style="margin-left:8px;color:var(--danger)">{p.cardError}</span>{:else}<span class="help" style="margin-left:8px">ou digite na maquininha e fature normalmente</span>{/if}
						{:else if p.card.status === 'pending'}
							<span class="tag" aria-live="polite"><i style="background:var(--st-agu)"></i>{p.card.message ?? 'Aguardando o cartão'} · {brl(p.card.request.amount_cents)}</span>
							<button class="btn sm" style="margin-left:8px" onclick={() => cancelCard(p)}>Cancelar</button>
						{:else}
							<span class="tag"><i style="background:var(--st-conf)"></i>Aprovado · {p.card.brand} final {p.card.last4} · NSU {p.card.nsu}</span>
						{/if}
					</div>
				{/if}
				{#if p.method?.kind === 'pix'}
					<div class="li" style="display:block">
						{#if !p.charge || p.charge.status === 'expired'}
							<button class="btn" disabled={pixBusy || p.amount <= 0} onclick={() => makePix(p)}><Icon name="qr" />{p.charge ? 'Gerar novo QR (o anterior expirou)' : 'Gerar QR Pix'}</button>
							<span class="help" style="margin-left:8px">ou confirme que o cliente pagou na sua chave</span>
						{:else if p.charge.status === 'pending'}
							<div class="qr">
								<!-- eslint-disable-next-line svelte/no-at-html-tags -- SVG gerado pelo servidor a partir do código Pix -->
								{@html p.charge.qr_svg}
								<span style="font-size:13px">Aguardando pagamento de {brl(p.charge.amount_cents)}…</span>
							</div>
							<div class="copy" style="margin-top:8px">
								<input class="inp" readonly value={p.charge.payload} aria-label="Pix copia e cola" />
								<button class="btn" onclick={() => navigator.clipboard?.writeText(p.charge!.payload).then(() => toasts.show('Código Pix copiado'))}><Icon name="copy" />Copiar</button>
							</div>
							{#if pixCfg?.pix_simulated}
								<button class="btn" style="margin-top:8px" onclick={() => simulate(p)}><Icon name="check" />Simular pagamento</button>
								<span class="help">Banco não conectado: use para testar.</span>
							{/if}
						{:else}
							<span class="tag"><i style="background:var(--st-fat)"></i>Pix recebido{p.charge.payer_name ? ` de ${p.charge.payer_name}` : ''}</span>
						{/if}
					</div>
				{/if}
			{/each}
		</div>
		<p class="sec" style="margin:8px 4px 0">Para dividir, toque em outra forma: ela recebe o que falta.</p>
	{/if}

	{#if order.client_id && rest > 0 && paid > 0}
		<label class="sw-row" style="margin-top:10px"><span>Deixar {brl(rest)} em débito para {order.client_name?.split(' ')[0]}</span><input type="checkbox" class="sw" bind:checked={leaveDebt} /></label>
	{/if}
	{#if order.client_phone}
		<label class="sw-row"><span>Enviar recibo pelo WhatsApp</span><input type="checkbox" class="sw" bind:checked={sendReceipt} /></label>
	{/if}
	{#if error}<div class="banner err" role="alert" style="margin-top:10px">{error}</div>{/if}
	<button class="btn pri lg" style="width:100%;margin-top:18px" disabled={!ok || busy || cardPending} onclick={bill}>
		<Icon name="check" />Faturar {brl(due)}
	</button>
</div>

<style>
	.cb-note { margin: 8px 0 0; font-size: 13px; }
</style>
