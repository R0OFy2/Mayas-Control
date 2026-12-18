<script lang="ts">
	// Assinaturas recorrentes de clientes (PC-04): planos, venda com link de
	// pagamento, uso do mês, mensalidades e cancelamento.
	import { page } from '$app/state';
	import { ApiError, get, post, put, qs } from '#lib/api/client.ts';
	import type { Client, MembershipDetail, MembershipList, MembershipPlan, MembershipStatus, PlanItem, Professional, Service } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateBR, dateTimeBR } from '#lib/format.ts';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Money from '#lib/ui/Money.svelte';

	let { services, pros }: { services: Service[]; pros: Professional[] } = $props();

	const canCreate = $derived(session.can('packages', 'create'));
	const canEdit = $derived(session.can('packages', 'edit'));

	let st = $state<'' | MembershipStatus>('');
	let data = $state<MembershipList | null>(null);
	let failed = $state(false);
	let insp = $state<null | 'plan' | 'sell' | 'detail'>(null);
	let busy = $state(false);
	let err = $state('');

	async function load() {
		try {
			data = await get<MembershipList>(`/memberships${qs({ status: st || null })}`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void st;
		load();
	});
	$effect(() => {
		const id = page.url.searchParams.get('id');
		if (id) openDetail(id);
	});

	const STATUS: Record<MembershipStatus, string> = { pending: 'Aguardando 1º pagamento', active: 'Ativa', past_due: 'Em atraso', cancelled: 'Cancelada' };
	const SCOLOR: Record<MembershipStatus, string> = { pending: 'var(--st-nc)', active: 'var(--st-conf)', past_due: 'var(--st-agu)', cancelled: 'var(--st-canc)' };
	const svcName = (id: string) => services.find((s) => s.id === id)?.name ?? 'Serviço';
	const itemsText = (items: PlanItem[]) => items.map((i) => `${i.qty}× ${svcName(i.service_id)}`).join(' + ');

	// ---- Plano ----
	type PlanForm = { id: string | null; name: string; description: string; price_cents: number; items: PlanItem[]; service_discount: number; product_discount: number; active: boolean; version: number | null };
	let pf = $state<PlanForm>({ id: null, name: '', description: '', price_cents: 0, items: [], service_discount: 0, product_discount: 0, active: true, version: null });
	let perr = $state<Record<string, string>>({});
	function openPlan(p?: MembershipPlan) {
		pf = p
			? { id: p.id, name: p.name, description: p.description, price_cents: p.price_cents, items: p.items.map((i) => ({ ...i })), service_discount: p.service_discount_bp / 100, product_discount: p.product_discount_bp / 100, active: p.active, version: p.version }
			: { id: null, name: '', description: '', price_cents: 0, items: [{ service_id: services[0]?.id ?? '', qty: 4 }], service_discount: 0, product_discount: 0, active: true, version: null };
		perr = {};
		insp = 'plan';
	}
	const perSession = $derived.by(() => {
		const n = pf.items.reduce((s, i) => s + (Number(i.qty) || 0), 0);
		return n > 0 ? Math.floor(pf.price_cents / n) : 0;
	});
	const fullPrice = $derived(pf.items.reduce((s, i) => s + (services.find((x) => x.id === i.service_id)?.price_cents ?? 0) * (Number(i.qty) || 0), 0));
	async function savePlan(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		perr = {};
		const body = {
			name: pf.name, description: pf.description, price_cents: pf.price_cents, items: pf.items.map((i) => ({ service_id: i.service_id, qty: Number(i.qty) })),
			service_discount_bp: Math.round(pf.service_discount * 100), product_discount_bp: Math.round(pf.product_discount * 100), active: pf.active, version: pf.version
		};
		try {
			if (pf.id) await put(`/membership-plans/${pf.id}`, body);
			else await post('/membership-plans', body);
			toasts.show(pf.id ? 'Plano atualizado' : 'Plano criado');
			insp = null;
			load();
		} catch (x) {
			if (x instanceof ApiError && x.field) perr = { [x.field]: x.message };
			else perr = { form: x instanceof ApiError ? x.message : 'Não foi possível salvar.' };
		} finally {
			busy = false;
		}
	}

	// ---- Venda ----
	let sf = $state<{ client: Client | null; term: string; found: Client[]; plan: string; method: 'pix' | 'card'; seller: string }>({ client: null, term: '', found: [], plan: '', method: 'pix', seller: '' });
	let soldLink = $state('');
	function openSell() {
		sf = { client: null, term: '', found: [], plan: data?.plans.find((p) => p.active)?.id ?? '', method: data?.pix_ready ? 'pix' : 'card', seller: session.me?.professional_id ?? '' };
		err = '';
		soldLink = '';
		insp = 'sell';
	}
	$effect(() => {
		const term = sf.term.trim();
		if (insp !== 'sell' || term.length < 2 || sf.client) return;
		const t = setTimeout(async () => (sf.found = await get<Client[]>(`/clients${qs({ q: term, limit: 6 })}`).catch(() => [])), 180);
		return () => clearTimeout(t);
	});
	async function doSell(e: SubmitEvent) {
		e.preventDefault();
		if (!sf.client) return;
		busy = true;
		err = '';
		try {
			const r = await post<MembershipDetail & { link: string }>('/memberships', { client_id: sf.client.id, plan_id: sf.plan, method: sf.method, seller_id: sf.seller || null });
			toasts.show(`Assinatura criada: link enviado para ${sf.client.full_name.split(' ')[0]} pelo WhatsApp`);
			load();
			detail = r;
			soldLink = r.link;
			insp = 'detail';
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível vender.';
		} finally {
			busy = false;
		}
	}

	// ---- Detalhe ----
	let detail = $state<MembershipDetail | null>(null);
	let cancelling = $state(false);
	let reason = $state('');
	let atEnd = $state(true);
	async function openDetail(id: string) {
		detail = null;
		soldLink = '';
		cancelling = false;
		insp = 'detail';
		try {
			detail = await get<MembershipDetail>(`/memberships/${id}`);
		} catch {
			toasts.error('Não foi possível abrir a assinatura.');
			insp = null;
		}
	}
	async function act(fn: () => Promise<unknown>, ok: string) {
		busy = true;
		try {
			await fn();
			toasts.show(ok);
			if (detail) detail = await get<MembershipDetail>(`/memberships/${detail.id}`);
			load();
		} catch (x) {
			toasts.error(x);
		} finally {
			busy = false;
		}
	}
	async function chargeNow() {
		if (!detail) return;
		busy = true;
		try {
			const r = await post<{ link: string; charged: boolean | null; error: string | null }>(`/memberships/${detail.id}/charge`, {});
			if (r.charged === true) toasts.show('Cartão cobrado: mensalidade paga');
			else if (r.charged === false) toasts.show(`Cartão recusado: ${r.error ?? ''}`);
			else toasts.show('Link de pagamento reenviado pelo WhatsApp');
			soldLink = r.link;
			detail = await get<MembershipDetail>(`/memberships/${detail.id}`);
			load();
		} catch (x) {
			toasts.error(x);
		} finally {
			busy = false;
		}
	}
	const INV: Record<string, string> = { pending: 'Em aberto', paid: 'Paga', void: 'Anulada' };
</script>

<div class="fin-bar">
	<span style="flex:1"></span>
	{#if canEdit}<button class="btn" onclick={() => openPlan()} disabled={!services.length}><Icon name="plus" />Novo plano</button>{/if}
	{#if canCreate}<button class="btn pri" onclick={openSell} disabled={!data?.plans.some((p) => p.active)}><Icon name="plus" />Vender assinatura</button>{/if}
</div>

{#if failed}
	<Empty text="Não foi possível carregar as assinaturas. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !data}
	<div class="skeleton" style="height:300px"></div>
{:else}
	<div class="kpis" style="grid-template-columns:repeat(auto-fit,minmax(150px,1fr))">
		<div class="kpi"><span class="cap">Assinantes ativas</span><span class="v">{data.numbers.active}</span><small>{data.plans.filter((p) => p.active).length} {data.plans.filter((p) => p.active).length === 1 ? 'plano à venda' : 'planos à venda'}</small></div>
		<div class="kpi"><span class="cap">Receita recorrente</span><span class="v">{brl(data.numbers.mrr_cents)}</span><small>Por mês, das ativas</small></div>
		<div class="kpi"><span class="cap">Recebido no mês</span><span class="v">{brl(data.numbers.paid_month_cents)}</span><small>Mensalidades pagas</small></div>
		<button class="kpi" class:alert={data.numbers.past_due > 0} onclick={() => (st = 'past_due')}><span class="cap">Em atraso</span><span class="v">{data.numbers.past_due}</span><small>{data.numbers.past_due ? 'Sessões suspensas até pagar' : 'Ninguém em atraso'}</small></button>
	</div>
	{#if !data.pix_ready}
		<div class="banner warn" role="status" style="border-radius:10px;margin-bottom:12px"><Icon name="alert" />Sem chave Pix no Financeiro: dá para vender só no cartão.{data.card_simulated ? ' O cartão está em modo simulado até o gateway ser configurado.' : ''}</div>
	{:else if data.card_simulated}
		<p class="sec" style="margin:0 0 12px">Cobrança no cartão em modo simulado até o gateway ser configurado. O Pix funciona normalmente.</p>
	{/if}

	<div class="lh">Planos</div>
	{#if !data.plans.length}
		<Empty text="Crie um plano mensal, como “Escova semanal: 4 escovas por R$ 160”. A cliente paga todo mês no cartão ou no Pix e usa as sessões na comanda, sem cobrança.">
			{#if canEdit}<button class="btn pri" onclick={() => openPlan()} disabled={!services.length}><Icon name="plus" />Novo plano</button>{/if}
		</Empty>
	{:else}
		<div class="list card" style="margin-bottom:20px">
			{#each data.plans as p (p.id)}
				<button class="li" onclick={() => canEdit && openPlan(p)} disabled={!canEdit}>
					<div class="grow" style="text-align:left">{p.name}{p.active ? '' : ' (fora de venda)'}<small>{itemsText(p.items) || 'Só descontos'}{p.service_discount_bp ? ` · ${p.service_discount_bp / 100}% nos demais serviços` : ''}{p.product_discount_bp ? ` · ${p.product_discount_bp / 100}% em produtos` : ''}</small></div>
					<span class="sec">{p.members} {p.members === 1 ? 'assinante' : 'assinantes'}</span>
					<b class="v money">{brl(p.price_cents)}/mês</b>
				</button>
			{/each}
		</div>
	{/if}

	<div class="fin-bar" style="margin-top:4px">
		<div class="lh" style="margin:0">Assinantes</div>
		<span style="flex:1"></span>
	<Seg label="Situação" bind:value={st} options={[['', 'Todas'], ['active', 'Ativas'], ['pending', 'Aguardando'], ['past_due', 'Em atraso'], ['cancelled', 'Canceladas']]} />
	</div>
	{#if !data.items.length}
		<Empty text={st ? 'Nenhuma assinatura nessa situação.' : 'Nenhuma assinante ainda.'} />
	{:else}
		<div class="list card">
			{#each data.items as m (m.id)}
				<button class="li" onclick={() => openDetail(m.id)}>
					<span class="tag" style="min-width:150px"><i style="background:{SCOLOR[m.status]}"></i>{STATUS[m.status]}</span>
					<div class="grow" style="text-align:left">{m.client_name}<small>{m.name} · {m.method === 'card' ? `cartão${m.card_last4 ? ` final ${m.card_last4}` : ' (a cadastrar)'}` : 'Pix'}{m.period_to && m.status !== 'cancelled' ? ` · ${m.cancel_at_period_end ? 'termina' : 'renova'} em ${dateBR(m.period_to)}` : ''}</small></div>
					<b class="v money">{brl(m.price_cents)}</b>
					<Icon name="r" />
				</button>
			{/each}
		</div>
	{/if}
{/if}

<Inspector open={insp === 'plan'} title={pf.id ? 'Editar plano' : 'Novo plano'} onclose={() => (insp = null)}>
	{#if insp === 'plan'}
		<form class="stack" id="plan-form" onsubmit={savePlan}>
			<Field label="Nome" id="mp-n" error={perr.name}><input id="mp-n" class="inp" maxlength="80" bind:value={pf.name} placeholder="Escova semanal" /></Field>
			<Field label="Valor por mês" id="mp-p" error={perr.price_cents}><Money id="mp-p" bind:value={pf.price_cents} /></Field>
			<div>
				<div class="lh">Serviços incluídos por mês</div>
				<div class="list card">
					{#each pf.items as it, k (k)}
						<div class="li">
							<select class="inp grow" aria-label="Serviço" bind:value={it.service_id}>
								{#each services as s (s.id)}<option value={s.id}>{s.name} · {brl(s.price_cents)}</option>{/each}
							</select>
							<input class="inp" style="width:72px" type="number" min="1" max="31" aria-label="Vezes por mês" bind:value={it.qty} />
							<button type="button" class="btn icon ghost" aria-label="Tirar serviço" onclick={() => pf.items.splice(k, 1)}><Icon name="x" /></button>
						</div>
					{/each}
					<button type="button" class="li" onclick={() => pf.items.push({ service_id: services.find((s) => !pf.items.some((i) => i.service_id === s.id))?.id ?? services[0]?.id ?? '', qty: 1 })}><Icon name="plus" />Incluir serviço</button>
				</div>
				{#if perr.items}<span class="err" role="alert">{perr.items}</span>{/if}
				{#if pf.items.length && pf.price_cents > 0}
					<p class="sec" style="margin:6px 0 0">Sessão sai por {brl(perSession)} (base da comissão).{fullPrice > pf.price_cents ? ` Avulso daria ${brl(fullPrice)}: economia de ${brl(fullPrice - pf.price_cents)} para a cliente.` : ''}</p>
				{/if}
			</div>
			<div class="grid2">
				<Field label="Desconto nos demais serviços (%)" id="mp-ds" error={perr.service_discount_bp}><input id="mp-ds" class="inp" type="number" min="0" max="50" bind:value={pf.service_discount} /></Field>
				<Field label="Desconto em produtos (%)" id="mp-dp"><input id="mp-dp" class="inp" type="number" min="0" max="50" bind:value={pf.product_discount} /></Field>
			</div>
			<Field label="Descrição (opcional)" id="mp-d" help="Aparece na página da assinatura da cliente"><textarea id="mp-d" class="inp" rows="2" maxlength="500" bind:value={pf.description}></textarea></Field>
			{#if pf.id}<label class="sw-row"><span>À venda</span><input type="checkbox" class="sw" bind:checked={pf.active} /></label>{/if}
			<p class="sec" style="margin:0">Mudar o plano não altera quem já assina: vale para as próximas vendas.</p>
			{#if perr.form}<div class="banner err" role="alert">{perr.form}</div>{/if}
		</form>
	{/if}
	{#snippet footer()}
		<button class="btn" onclick={() => (insp = null)}>Cancelar</button>
		<button class="btn pri" type="submit" form="plan-form" disabled={busy}>Salvar plano</button>
	{/snippet}
</Inspector>

<Inspector open={insp === 'sell'} title="Vender assinatura" onclose={() => (insp = null)}>
	{#if insp === 'sell' && data}
		<form class="stack" id="sell-form" onsubmit={doSell}>
			<Field label="Cliente" id="ms-c">
				{#if sf.client}
					<div class="row-flex"><b class="grow">{sf.client.full_name}</b><button type="button" class="btn ghost" onclick={() => { sf.client = null; sf.term = ''; }}>Trocar</button></div>
				{:else}
					<div style="position:relative">
						<input id="ms-c" class="inp" style="width:100%" type="search" placeholder="Nome ou telefone" bind:value={sf.term} autocomplete="off" />
						{#if sf.found.length && sf.term.trim().length >= 2}
							<div class="list card" style="position:absolute;left:0;right:0;top:calc(100% + 4px);z-index:5">
								{#each sf.found as c (c.id)}
									<button type="button" class="li" style="width:100%;text-align:left" onclick={() => { sf.client = c; sf.found = []; }}><div class="grow">{c.full_name}<small>{c.phone ?? 'sem celular'}</small></div></button>
								{/each}
							</div>
						{/if}
					</div>
				{/if}
			</Field>
			<Field label="Plano" id="ms-p">
				<select id="ms-p" class="inp" bind:value={sf.plan}>
					{#each data.plans.filter((p) => p.active) as p (p.id)}<option value={p.id}>{p.name} · {brl(p.price_cents)}/mês</option>{/each}
				</select>
			</Field>
			<fieldset class="stack" style="border:0;padding:0;margin:0">
				<legend class="lh">Como a cliente paga</legend>
				<label class="sp-radio"><input type="radio" name="ms-m" value="pix" bind:group={sf.method} disabled={!data.pix_ready} /> Pix todo mês (recebe o link pelo WhatsApp)</label>
				<label class="sp-radio"><input type="radio" name="ms-m" value="card" bind:group={sf.method} /> Cartão de crédito (cobrança automática)</label>
			</fieldset>
			<Field label="Quem vendeu" id="ms-s">
				<select id="ms-s" class="inp" bind:value={sf.seller}>
					<option value="">Ninguém (balcão)</option>
					{#each pros as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
				</select>
			</Field>
			<p class="sec" style="margin:0">A cliente recebe um link para {sf.method === 'pix' ? 'pagar a 1ª mensalidade por Pix' : 'cadastrar o cartão'}. A assinatura ativa no pagamento e renova todo mês no mesmo dia.</p>
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
		</form>
	{/if}
	{#snippet footer()}
		<button class="btn" onclick={() => (insp = null)}>Cancelar</button>
		<button class="btn pri" type="submit" form="sell-form" disabled={busy || !sf.client || !sf.plan}>Vender e enviar link</button>
	{/snippet}
</Inspector>

<Inspector open={insp === 'detail'} title={detail?.client_name ?? 'Assinatura'} subtitle={detail ? `${detail.name} · ${brl(detail.price_cents)}/mês` : ''} onclose={() => (insp = null)}>
	{#if !detail}
		<div class="skeleton" style="height:240px"></div>
	{:else}
		<div class="stack">
			<div class="row-flex">
				<span class="tag"><i style="background:{SCOLOR[detail.status]}"></i>{STATUS[detail.status]}</span>
				<span class="sec">{detail.method === 'card' ? `Cartão${detail.card_last4 ? ` final ${detail.card_last4}` : ' ainda não cadastrado'}` : 'Pix mensal'}</span>
			</div>
			{#if soldLink}
				<div class="note">Link da cliente (enviado pelo WhatsApp): <a href={new URL(soldLink).pathname} target="_blank" rel="noopener">abrir</a>
					<button class="btn ghost sm" onclick={() => navigator.clipboard?.writeText(soldLink).then(() => toasts.show('Link copiado'))}><Icon name="copy" />Copiar</button></div>
			{/if}
			{#if detail.cancel_at_period_end && detail.status !== 'cancelled'}
				<div class="banner warn" role="status" style="border-radius:10px">Cancelamento agendado: vale até {detail.period_to ? dateBR(detail.period_to) : 'o fim do período'} e não renova.</div>
			{/if}
			{#if detail.status === 'cancelled'}
				<div class="note">Cancelada{detail.cancelled_at ? ` em ${dateTimeBR(detail.cancelled_at)}` : ''}{detail.cancel_reason ? `: ${detail.cancel_reason}` : ''}.</div>
			{/if}
			{#if detail.usage.length}
				<div>
					<div class="lh">Uso {detail.period_from && detail.period_to ? `de ${dateBR(detail.period_from)} a ${dateBR(detail.period_to)}` : 'do mês'}</div>
					<div class="list card">
						{#each detail.usage as u (u.service_id)}
							<div class="li"><div class="grow">{u.service_name}<small>{u.included - u.used > 0 ? `${u.included - u.used} ${u.included - u.used === 1 ? 'restante' : 'restantes'}` : 'Todas usadas este mês'}</small></div><b class="v">{u.used} de {u.included}</b></div>
						{/each}
					</div>
				</div>
			{/if}
			{#if detail.service_discount_bp || detail.product_discount_bp}
				<p class="sec" style="margin:0">Desconto de assinante na comanda: {detail.service_discount_bp ? `${detail.service_discount_bp / 100}% nos demais serviços` : ''}{detail.service_discount_bp && detail.product_discount_bp ? ' e ' : ''}{detail.product_discount_bp ? `${detail.product_discount_bp / 100}% em produtos` : ''}.</p>
			{/if}
			<div>
				<div class="lh">Mensalidades</div>
				<div class="list card">
					{#each detail.invoices as inv (inv.id)}
						<div class="li">
							<div class="grow">{dateBR(inv.period_from)} a {dateBR(inv.period_to)}<small>{INV[inv.status]}{inv.paid_at ? ` em ${dateTimeBR(inv.paid_at)}` : ''} · {inv.method === 'card' ? 'cartão' : 'Pix'}{inv.status === 'pending' && inv.last_error ? ` · ${inv.attempts} ${inv.attempts === 1 ? 'tentativa' : 'tentativas'}: ${inv.last_error}` : ''}{inv.status === 'pending' && inv.next_attempt_at && inv.method === 'card' ? ` · nova tentativa ${dateTimeBR(inv.next_attempt_at)}` : ''}</small></div>
							<b class="v money">{brl(inv.amount_cents)}</b>
						</div>
					{:else}
						<div class="li"><div class="grow sec">Sem mensalidades.</div></div>
					{/each}
				</div>
			</div>
			{#if canEdit && detail.status !== 'cancelled'}
				<div class="row-flex">
					{#if detail.open_invoice}<button class="btn" disabled={busy} onclick={chargeNow}><Icon name={detail.method === 'card' && detail.card_last4 ? 'card' : 'send'} />{detail.method === 'card' && detail.card_last4 ? 'Cobrar agora no cartão' : 'Reenviar link de pagamento'}</button>{/if}
					{#if detail.cancel_at_period_end}
						<button class="btn" disabled={busy} onclick={() => act(() => post(`/memberships/${detail!.id}/resume`, {}), 'Cancelamento desfeito')}><Icon name="undo" />Desfazer cancelamento</button>
					{:else if !cancelling}
						<button class="btn danger" onclick={() => { cancelling = true; reason = ''; atEnd = detail?.status === 'active'; }}><Icon name="ban" />Cancelar assinatura</button>
					{/if}
				</div>
				{#if cancelling}
					<div class="card" style="padding:12px">
						<Field label="Motivo" id="mc-r"><input id="mc-r" class="inp" bind:value={reason} placeholder="Ex.: mudou de cidade" /></Field>
						{#if detail.status === 'active'}
							<label class="sw-row"><span>Deixar usar até o fim do período pago</span><input type="checkbox" class="sw" bind:checked={atEnd} /></label>
						{/if}
						<div class="row-flex">
							<button class="btn" onclick={() => (cancelling = false)}>Voltar</button>
							<button class="btn danger" disabled={busy || !reason.trim()} onclick={() => act(() => post(`/memberships/${detail!.id}/cancel`, { reason, at_period_end: atEnd }), atEnd && detail?.status === 'active' ? 'Cancelamento agendado para o fim do período' : 'Assinatura cancelada').then(() => (cancelling = false))}>Confirmar cancelamento</button>
						</div>
					</div>
				{/if}
			{/if}
		</div>
	{/if}
</Inspector>
