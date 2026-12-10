<script lang="ts">
	import { get, post, put } from '#lib/api/client.ts';
	import { brl, dateBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';

	type Plan = { plan: string; label: string; audience: string; price_cents: number; max_professionals: number | null };
	type Sub = {
		id: string; plan: string; status: string; price_cents: number;
		current_period_start: string; current_period_end: string; grace_until: string | null;
		billing_day: number; pending_plan: string | null; adjustment_cents: number;
		cancelled_at: string | null; cancel_reason: string | null; refund_cents: number;
	};
	type Invoice = {
		id: string; kind: string; plan: string; period_start: string; period_end: string; due_on: string;
		amount_cents: number; status: string; paid_at: string | null; method: string | null;
		pay_url: string | null; pix_payload: string | null; refunded_cents: number;
	};
	type View = {
		subscription: Sub | null; tenant_status: string; plans: Plan[]; invoices: Invoice[];
		refund_preview_cents: number; active_professionals: number; today: string; simulated: boolean; grace_days: number;
	};

	let v = $state<View | null>(null);
	let failed = $state(false);
	let day = $state(10);
	let again = $state('equipe');
	const form = new FormState();

	async function load() {
		try {
			apply(await get<View>('/subscription'));
		} catch {
			failed = true;
		}
	}
	function apply(r: View) {
		v = r;
		failed = false;
		day = r.subscription?.billing_day ?? 10;
		if (session.me && session.me.tenant.status !== r.tenant_status) session.load();
	}
	$effect(() => { load(); });

	const STATUS: Record<string, [string, string]> = {
		trial: ['Teste grátis', 'var(--st-nc)'],
		active: ['Em dia', 'var(--st-conf)'],
		past_due: ['Em atraso', 'var(--st-agu)'],
		read_only: ['Modo leitura', 'var(--st-canc)'],
		cancelled: ['Cancelada', 'var(--st-fat)']
	};
	const INV: Record<string, string> = { open: 'Em aberto', paid: 'Paga', void: 'Anulada', refunded: 'Reembolsada' };
	const METHOD: Record<string, string> = { pix: 'Pix', card: 'Cartão', boleto: 'Boleto', credit: 'Crédito' };
	const plans = $derived(v?.plans ?? []);
	const label = (p: string | null | undefined) => plans.find((x) => x.plan === p)?.label ?? p ?? '';
	const sub = $derived(v?.subscription ?? null);
	const cancelled = $derived(v?.tenant_status === 'cancelled' || sub?.status === 'cancelled');
	const trial = $derived(sub?.status === 'trialing');
	const open = $derived((v?.invoices ?? []).filter((i) => i.status === 'open'));
	const currentPrice = $derived(plans.find((p) => p.plan === sub?.plan)?.price_cents ?? 0);
	const what = (i: Invoice) => (i.kind === 'upgrade' ? `Diferença da troca para o ${label(i.plan)}` : i.kind === 'reactivation' ? `Reativação, plano ${label(i.plan)}` : `Mensalidade ${label(i.plan)}`);
	const fits = (p: Plan) => p.max_professionals === null || (v?.active_professionals ?? 0) <= p.max_professionals;
	const graceEnd = (due: string) => {
		const d = new Date(due + 'T12:00:00');
		d.setDate(d.getDate() + (v?.grace_days ?? 15));
		return dateBR(d.toISOString());
	};

	async function choose(p: Plan) {
		if (!sub) return;
		let text: string;
		if (trial) text = 'Durante o teste a troca vale na hora e não gera cobrança.';
		else if (p.price_cents > currentPrice) text = 'A troca vale agora. Você paga só a diferença proporcional aos dias que faltam no período.';
		else text = `Você continua no ${label(sub.plan)} até ${dateBR(sub.current_period_end)}. Depois disso a mensalidade passa a ${brl(p.price_cents)}.`;
		if (!(await dialog.confirm(`Mudar para o plano ${p.label}?`, text, 'Mudar plano', false))) return;
		const r = await form.run(() => put<View>('/subscription/plan', { plan: p.plan }), 'Plano atualizado');
		if (r) apply(r);
	}
	async function keep() {
		if (!sub) return;
		const r = await form.run(() => put<View>('/subscription/plan', { plan: sub.plan }), 'Mudança de plano desfeita');
		if (r) apply(r);
	}
	async function saveDay() {
		const r = await form.run(() => put<View>('/subscription/billing-day', { billing_day: day }), 'Dia de vencimento atualizado');
		if (r) apply(r);
	}
	async function pay(i: Invoice, method: string) {
		const r = await form.run(() => post<View>(`/subscription/invoices/${i.id}/pay`, { method }), 'Pagamento confirmado');
		if (r) apply(r);
	}
	async function copy(t: string) {
		await navigator.clipboard.writeText(t);
		toasts.show('Código Pix copiado');
	}
	async function cancel() {
		if (!v) return;
		const refund = v.refund_preview_cents;
		const text = refund > 0
			? `Devolvemos ${brl(refund)} pelos dias que faltam. O sistema fica em modo leitura e seus dados continuam guardados. Conte o motivo:`
			: 'O sistema fica em modo leitura e seus dados continuam guardados. Conte o motivo:';
		const reason = await dialog.reason('Cancelar a assinatura?', text, 'Cancelar assinatura');
		if (!reason) return;
		const r = await form.run(() => post<View>('/subscription/cancel', { reason }), 'Assinatura cancelada');
		if (r) apply(r);
	}
	async function reactivate() {
		const r = await form.run(() => post<View>('/subscription/reactivate', { plan: again }), 'Assinatura reativada');
		if (r) apply(r);
	}
</script>

<Page title="Minha assinatura" subtitle="Plano, vencimento e faturas do Mayas Control">
	<div class="settings-list">
		{#if failed}
			<Empty text="Não foi possível carregar a assinatura. Verifique a conexão.">
				<button class="btn" onclick={load}>Tentar de novo</button>
			</Empty>
		{:else if !v}
			<div class="card skeleton" style="height:140px"></div>
			<div class="card skeleton" style="height:220px"></div>
		{:else}
			{@const st = STATUS[v.tenant_status] ?? ['', 'var(--st-fat)']}
			<section class="card sub-head" aria-label="Situação">
				<div>
					<div class="cap">Plano atual</div>
					<div class="sub-plan">{label(sub?.plan)} <span class="tag"><i style="background:{st[1]}"></i>{st[0]}</span></div>
					{#if sub && !cancelled}
						<div class="sub-meta">
							{#if trial}
								Teste grátis até <b>{dateBR(sub.current_period_end)}</b>. Depois, {brl(currentPrice)} por mês.
							{:else}
								{brl(sub.price_cents)} por mês. Próximo vencimento em <b>{dateBR(sub.current_period_end)}</b>.
							{/if}
						</div>
					{:else if sub?.cancelled_at}
						<div class="sub-meta">Cancelada em {dateBR(sub.cancelled_at)}{#if sub.refund_cents}. Reembolso de {brl(sub.refund_cents)}{/if}.</div>
					{/if}
					{#if sub?.pending_plan && !cancelled}
						<div class="sub-note">Muda para o {label(sub.pending_plan)} em {dateBR(sub.current_period_end)}. <button class="lnk" onclick={keep} disabled={form.busy}>Manter o {label(sub.plan)}</button></div>
					{/if}
				</div>
				<div class="kv sub-kv">
					<div><span class="cap">Profissionais ativas</span><b>{v.active_professionals}</b></div>
					<div><span class="cap">Vence todo dia</span><b>{sub?.billing_day ?? '—'}</b></div>
				</div>
			</section>

			{#if v.tenant_status === 'past_due' && open[0]}
				<div class="banner warn" role="status">A fatura de {dateBR(open[0].due_on)} está em atraso. Agenda, clientes e configurações seguem funcionando até {graceEnd(open[0].due_on)}; depois o sistema entra em modo leitura.</div>
			{:else if v.tenant_status === 'read_only'}
				<div class="banner err" role="status">O sistema está em modo leitura porque a fatura passou da carência de {v.grace_days} dias. Ao pagar, tudo volta na hora.</div>
			{/if}

			{#each open as i (i.id)}
				<section class="card inv-open" aria-label="Fatura em aberto">
					<div class="row-flex" style="justify-content:space-between;align-items:baseline">
						<div>
							<div class="hl">{what(i)}</div>
							<div class="sub-meta">Período de {dateBR(i.period_start)} a {dateBR(i.period_end)} · vence em {dateBR(i.due_on)}</div>
						</div>
						<b class="inv-amt">{brl(i.amount_cents)}</b>
					</div>
					{#if i.pix_payload}
						<div class="pix">
							<code>{i.pix_payload}</code>
							<button class="btn" onclick={() => copy(i.pix_payload ?? '')}>Copiar Pix</button>
						</div>
					{/if}
					<div class="row-flex" style="gap:8px;flex-wrap:wrap">
						{#if i.pay_url && !v.simulated}<a class="btn pri" href={i.pay_url} target="_blank" rel="noopener">Pagar com cartão ou boleto</a>{/if}
						{#if v.simulated}
							<button class="btn pri" onclick={() => pay(i, 'pix')} disabled={form.busy}>Pagar com Pix (simulado)</button>
							<button class="btn" onclick={() => pay(i, 'card')} disabled={form.busy}>Pagar com cartão (simulado)</button>
						{/if}
					</div>
					{#if v.simulated}<p class="help">Cobrança simulada: nenhum valor é cobrado de verdade até o gateway de pagamento ser definido.</p>{/if}
				</section>
			{/each}

			{#if cancelled}
				<section class="card" style="padding:20px;display:grid;gap:12px" aria-label="Reativar">
					<div class="hl">Reativar a assinatura</div>
					<p class="sub-meta">Seus dados continuam aqui. Escolha o plano: o sistema volta na hora e a primeira fatura vence hoje.</p>
					<div class="row-flex" style="gap:8px;flex-wrap:wrap">
						<select class="inp" style="max-width:260px" bind:value={again} aria-label="Plano">
							{#each plans as p (p.plan)}<option value={p.plan} disabled={!fits(p)}>{p.label} · {brl(p.price_cents)}{fits(p) ? '' : ' (equipe maior que o plano)'}</option>{/each}
						</select>
						<button class="btn pri" onclick={reactivate} disabled={form.busy}>Reativar</button>
					</div>
				</section>
			{:else}
				<section aria-labelledby="planos-t">
					<div class="hl" id="planos-t" style="margin-bottom:10px">Planos</div>
					<div class="plans">
						{#each plans as p (p.plan)}
							{@const current = p.plan === sub?.plan}
							<div class="card plan" class:current>
								<div class="hl">{p.label}</div>
								<div class="cap">{p.audience}</div>
								<div class="plan-price">{brl(p.price_cents)}<span>/mês</span></div>
								<div class="cap">{p.max_professionals === null ? 'Profissionais ilimitadas' : p.max_professionals === 1 ? '1 profissional' : `Até ${p.max_professionals} profissionais`}</div>
								{#if current}
									<span class="pill">Plano atual</span>
								{:else if !fits(p)}
									<span class="cap" style="color:var(--text2)">Você tem {v.active_professionals} profissionais ativas</span>
								{:else}
									<button class="btn" onclick={() => choose(p)} disabled={form.busy}>{p.price_cents > currentPrice ? 'Fazer upgrade' : 'Mudar para este'}</button>
								{/if}
							</div>
						{/each}
					</div>
					<p class="help" style="margin-top:8px">Upgrade vale na hora, cobrando só a diferença dos dias que faltam. Rebaixar vale a partir do próximo vencimento. Valores provisórios.</p>
				</section>

				<section class="card" style="padding:20px;display:grid;gap:12px" aria-label="Dia de vencimento">
					<div class="hl">Dia de vencimento</div>
					<div class="row-flex" style="gap:8px">
						<select class="inp" style="max-width:120px" bind:value={day} aria-label="Dia do mês">
							{#each Array.from({ length: 28 }, (_, k) => k + 1) as d (d)}<option value={d}>Dia {d}</option>{/each}
						</select>
						<button class="btn" onclick={saveDay} disabled={form.busy || day === sub?.billing_day || open.length > 0}>Salvar</button>
					</div>
					<p class="help">{open.length ? 'Pague a fatura em aberto antes de trocar o dia.' : 'Os dias a mais ou a menos entram como ajuste na próxima fatura. Vencimentos vão até o dia 28 para valer em todos os meses.'}</p>
				</section>
			{/if}

			<section aria-labelledby="faturas-t">
				<div class="hl" id="faturas-t" style="margin-bottom:10px">Faturas</div>
				{#if v.invoices.length === 0}
					<Empty text={trial ? 'Nenhuma fatura ainda. A primeira sai 5 dias antes do fim do teste.' : 'Nenhuma fatura ainda. Elas aparecem aqui assim que forem emitidas.'} />
				{:else}
					<div class="card" style="overflow:auto">
						<table class="tbl">
							<thead><tr><th>Vencimento</th><th>Descrição</th><th>Situação</th><th class="num">Valor</th></tr></thead>
							<tbody>
								{#each v.invoices as i (i.id)}
									<tr style="cursor:default">
										<td>{dateBR(i.due_on)}</td>
										<td>{what(i)}<div class="cap">{dateBR(i.period_start)} a {dateBR(i.period_end)}</div></td>
										<td>{INV[i.status] ?? i.status}{#if i.paid_at}<div class="cap">{dateBR(i.paid_at)}{i.method ? ` · ${METHOD[i.method] ?? i.method}` : ''}</div>{/if}{#if i.refunded_cents}<div class="cap">Reembolso de {brl(i.refunded_cents)}</div>{/if}</td>
										<td class="num">{brl(i.amount_cents)}</td>
									</tr>
								{/each}
							</tbody>
						</table>
					</div>
				{/if}
			</section>

			{#if !cancelled}
				<section class="card" style="padding:20px;display:grid;gap:10px" aria-label="Cancelar">
					<div class="hl">Cancelar assinatura</div>
					<p class="sub-meta">
						{#if v.refund_preview_cents > 0}Se cancelar hoje, devolvemos {brl(v.refund_preview_cents)} pelos dias que faltam.{:else}Cancelar não gera multa.{/if}
						Seus dados ficam guardados em modo leitura e você pode reativar quando quiser.
					</p>
					<div><button class="btn danger" onclick={cancel} disabled={form.busy}>Cancelar assinatura</button></div>
				</section>
			{/if}

			<p class="help-box">Só o proprietário vê e altera a assinatura. Em atraso, a agenda, as clientes e as configurações continuam funcionando por {v.grace_days} dias; depois o sistema fica em modo leitura até o pagamento, sem perder nenhum dado.</p>
		{/if}
	</div>
</Page>

<style>
	.sub-head { padding: 20px; display: grid; grid-template-columns: 1fr auto; gap: 16px; align-items: start; }
	.sub-plan { font-size: 24px; font-weight: 700; letter-spacing: -0.01em; display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
	.sub-meta { color: var(--text2); font-size: 14px; margin-top: 4px; }
	.sub-note { margin-top: 8px; font-size: 14px; }
	.sub-kv { min-width: 260px; }
	.inv-open { padding: 20px; display: grid; gap: 14px; border-left: 3px solid var(--st-agu); }
	.inv-amt { font-size: 24px; font-variant-numeric: tabular-nums; }
	.pix { display: flex; gap: 8px; align-items: center; }
	.pix code { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; background: var(--fill); padding: 8px 10px; border-radius: var(--r-ctl); font-size: 12px; }
	.plans { display: grid; grid-template-columns: repeat(auto-fill, minmax(170px, 1fr)); gap: 12px; }
	.plan { padding: 16px; display: grid; gap: 6px; align-content: start; }
	.plan.current { box-shadow: inset 0 0 0 2px var(--accent); }
	.plan-price { font-size: 22px; font-weight: 700; font-variant-numeric: tabular-nums; margin: 4px 0; }
	.plan-price span { font-size: 13px; font-weight: 400; color: var(--text2); }
	.plan .btn, .plan .pill { justify-self: start; margin-top: 6px; }
	@media (max-width: 600px) {
		.sub-head { grid-template-columns: 1fr; }
		.sub-kv { min-width: 0; }
	}
</style>
