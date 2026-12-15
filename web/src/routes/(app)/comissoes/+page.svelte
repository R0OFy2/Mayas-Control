<script lang="ts">
	// Comissões (seção 5.7): a fechar por profissional com a conta explicada,
	// bonificações e descontos, fechamento e pagamento em lote, recibo assinado.
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { ApiError, get, post, qs } from '#lib/api/client.ts';
	import type {
		Account, ClosingDetail, CommissionClosing, CommissionLine, CommissionSimulation, CommissionSummary, FinOverview, Payout, PayoutBatchList,
		PayoutPreview, Professional
	} from '#lib/api/types.ts';
	import PixKeyForm from '#lib/team/PixKeyForm.svelte';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, dateBR, dateTimeBR, downloadCsv } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Money from '#lib/ui/Money.svelte';
	import Steps from '#lib/commissions/Steps.svelte';
	import SignaturePad from '#lib/commissions/SignaturePad.svelte';
	import GoalsView from '#lib/commissions/GoalsView.svelte';
	import RankingView from '#lib/commissions/RankingView.svelte';

	type View = 'fechar' | 'fechamentos' | 'metas' | 'ranking';
	type Part = 'mes' | 'q1' | 'q2';
	const sp = page.url.searchParams;
	let view = $state<View>((sp.get('visao') as View) || 'fechar');
	let month = $state(sp.get('mes') || '');
	let part = $state<Part>((sp.get('parte') as Part) || 'mes');
	let today = $state('');

	const special = $derived(session.can('commissions', 'special'));
	const canEdit = $derived(session.can('commissions', 'edit'));
	const me = $derived(session.me?.professional_id ?? null);

	const MONTHS = ['janeiro', 'fevereiro', 'março', 'abril', 'maio', 'junho', 'julho', 'agosto', 'setembro', 'outubro', 'novembro', 'dezembro'];
	const range = $derived.by(() => {
		if (!month) return null;
		const [y, m] = month.split('-').map(Number) as [number, number];
		const last = new Date(Date.UTC(y, m, 0)).getUTCDate();
		const d = (n: number) => `${month}-${String(n).padStart(2, '0')}`;
		const name = `${MONTHS[m - 1]} de ${y}`;
		if (part === 'q1') return { from: d(1), to: d(15), label: `1ª quinzena de ${name}` };
		if (part === 'q2') return { from: d(16), to: d(last), label: `2ª quinzena de ${name}` };
		return { from: d(1), to: d(last), label: name };
	});
	function shift(n: number) {
		const [y, m] = month.split('-').map(Number) as [number, number];
		const d = new Date(Date.UTC(y, m - 1 + n, 1));
		month = `${d.getUTCFullYear()}-${String(d.getUTCMonth() + 1).padStart(2, '0')}`;
	}

	let summary = $state<CommissionSummary | null>(null);
	let closings = $state<CommissionClosing[] | null>(null);
	let failed = $state(false);
	let accounts = $state<Account[]>([]);
	let pros = $state<Professional[]>([]);
	let picked = $state<string[]>([]);

	let seq = 0;
	async function load() {
		const my = ++seq;
		try {
			if (!month) {
				const o = await get<FinOverview>('/finance/summary').catch(() => null);
				const t = o?.today ?? new Date().toISOString().slice(0, 10);
				today = t;
				month = t.slice(0, 7);
				return;
			}
			const p = { from: range?.from, to: range?.to };
			if (view === 'metas' || view === 'ranking') return;
			if (view === 'fechar') {
				const s = await get<CommissionSummary>(`/commissions/summary${qs(p)}`);
				if (my !== seq) return;
				summary = s;
			} else {
				const c = await get<CommissionClosing[]>(`/commissions/closings${qs(p)}`);
				if (my !== seq) return;
				closings = c;
				if (special) get<PayoutBatchList>('/commissions/payouts').then((b) => (batches = b)).catch(() => {});
			}
			failed = false;
		} catch {
			if (my === seq) failed = true;
		}
	}
	$effect(() => {
		void view;
		void month;
		void part;
		picked = [];
		load();
	});
	$effect(() => {
		const u = new URL(page.url.href);
		u.searchParams.set('visao', view);
		u.searchParams.set('parte', part);
		if (month) u.searchParams.set('mes', month);
		if (u.search !== page.url.search) goto(u.pathname + u.search, { replace: true, shallow: true });
	});
	$effect(() => {
		if (special) get<Account[]>('/finance/accounts').then((a) => (accounts = a.filter((x) => x.active))).catch(() => {});
		if (canEdit) get<Professional[]>('/team/professionals').then((p) => (pros = p.filter((x) => x.active))).catch(() => {});
		if (!today) get<FinOverview>('/finance/summary').then((o) => (today = o.today)).catch(() => {});
	});

	const rows = $derived(summary?.rows ?? []);
	const openRows = $derived(rows.filter((r) => r.lines > 0));
	const sumTotal = $derived(rows.reduce((s, r) => s + (r.lines > 0 ? r.total_cents : 0), 0));
	const payable = $derived((closings ?? []).filter((c) => c.status === 'closed'));
	const pickedClosings = $derived((closings ?? []).filter((c) => picked.includes(c.id)));
	function toggle(id: string) {
		picked = picked.includes(id) ? picked.filter((x) => x !== id) : [...picked, id];
	}

	// ---- inspetores ----
	let insp = $state<'sim' | 'closing' | 'adj' | 'pay' | 'sign' | null>(null);
	let busy = $state(false);
	let err = $state('');
	let sim = $state<CommissionSimulation | null>(null);
	let det = $state<ClosingDetail | null>(null);
	let link = $state('');

	async function openSim(pro: string) {
		if (!range) return;
		sim = null;
		insp = 'sim';
		try {
			sim = await get<CommissionSimulation>(`/commissions/simulate${qs({ professional_id: pro, from: range.from, to: range.to })}`);
		} catch (x) {
			toasts.error(x);
			insp = null;
		}
	}
	let detPix = $state<Payout[]>([]);
	async function openClosing(id: string) {
		det = null;
		link = '';
		detPix = [];
		insp = 'closing';
		get<Payout[]>(`/commissions/closings/${id}/payouts`).then((p) => (detPix = p)).catch(() => {});
		try {
			det = await get<ClosingDetail>(`/commissions/closings/${id}`);
		} catch (x) {
			toasts.error(x);
			insp = null;
		}
	}

	async function closeFor(ids: string[]) {
		if (!range || !ids.length) return;
		const names = rows.filter((r) => ids.includes(r.professional_id)).map((r) => r.professional_name);
		const ok = await dialog.confirm(
			ids.length === 1 ? `Fechar as comissões de ${names[0]}?` : `Fechar as comissões de ${ids.length} profissionais?`,
			`Período: ${range.label}. Os lançamentos ficam travados e os vales que couberem são descontados. Dá para cancelar o fechamento enquanto não for pago.`,
			'Fechar'
		);
		if (!ok) return;
		busy = true;
		try {
			const r = await post<{ created: CommissionClosing[]; skipped: { professional_id: string; reason: string }[] }>('/commissions/closings', {
				from: range.from, to: range.to, professional_ids: ids
			});
			const n = r.created.length;
			toasts.show(n ? `${n} ${n === 1 ? 'fechamento criado' : 'fechamentos criados'}: ${brl(r.created.reduce((s, c) => s + c.total_cents, 0))}` : 'Nada para fechar');
			for (const s of r.skipped) toasts.show(`${rows.find((x) => x.professional_id === s.professional_id)?.professional_name ?? ''}: ${s.reason}`);
			insp = null;
			picked = [];
			if (n) {
				view = 'fechamentos';
			} else load();
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		} finally {
			busy = false;
		}
	}

	// ---- bonificação/desconto ----
	let adj = $state({ pro: '', kind: 'bonus' as 'bonus' | 'deduction', amount: 0, on: '', notes: '' });
	function openAdj(pro = '') {
		adj = { pro, kind: 'bonus', amount: 0, on: range && today >= range.from && today <= range.to ? today : (range?.to ?? today), notes: '' };
		err = '';
		insp = 'adj';
	}
	async function saveAdj() {
		busy = true;
		err = '';
		try {
			const l = await post<CommissionLine>('/commissions/adjustments', {
				professional_id: adj.pro, kind: adj.kind, amount_cents: adj.amount, competence_on: adj.on || null, notes: adj.notes
			});
			toasts.show(`${adj.kind === 'bonus' ? 'Bonificação' : 'Desconto'} de ${brl(l.amount_cents)} para ${l.professional_name}`, async () => {
				await post(`/commissions/lines/${l.id}/reverse`, {}).catch((x) => toasts.error(x));
				load();
			});
			insp = null;
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível salvar.';
		} finally {
			busy = false;
		}
	}
	async function reverseLine(l: CommissionLine) {
		if (!(await dialog.confirm(`Estornar "${l.notes}"?`, 'O lançamento some do que falta pagar.', 'Estornar'))) return;
		try {
			await post(`/commissions/lines/${l.id}/reverse`, {});
			toasts.show('Lançamento estornado');
			if (sim) openSim(sim.professional_id);
			load();
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		}
	}

	// ---- pagamento em lote ----
	let pay = $state({ account: '', on: '' });
	let payMode = $state<'pix' | 'manual'>('pix');
	let preview = $state<PayoutPreview | null>(null);
	let pixDone = $state<Payout[] | null>(null);
	let batches = $state<PayoutBatchList | null>(null);
	function openPay(ids: string[]) {
		picked = ids;
		pay = { account: accounts.find((a) => a.kind === 'bank')?.id ?? accounts[0]?.id ?? '', on: today };
		err = '';
		preview = null;
		pixDone = null;
		payMode = 'pix';
		insp = 'pay';
		get<PayoutPreview>(`/commissions/payouts/preview${qs({ ids: ids.join(',') })}`)
			.then((p) => {
				preview = p;
				if (p.total_cents === 0) payMode = 'manual';
			})
			.catch(() => (payMode = 'manual'));
	}
	async function doPix() {
		if (!preview) return;
		const ids = preview.items.filter((i) => !i.blocked).map((i) => i.closing_id);
		busy = true;
		err = '';
		try {
			const r = await post<{ number: number; items: Payout[] }>('/commissions/payouts', { ids, account_id: pay.account, expected_total_cents: preview.total_cents });
			pixDone = r.items;
			const ok = r.items.filter((i) => i.status === 'sent');
			toasts.show(`Lote nº ${r.number}: ${ok.length} de ${r.items.length} Pix enviados (${brl(ok.reduce((s, i) => s + i.amount_cents, 0))})`);
			picked = [];
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível enviar.';
		} finally {
			busy = false;
		}
	}
	async function checkPix(p: Payout) {
		try {
			const n = await post<Payout>(`/commissions/payouts/items/${p.id}/check`, {});
			detPix = detPix.map((x) => (x.id === n.id ? n : x));
			if (pixDone) pixDone = pixDone.map((x) => (x.id === n.id ? n : x));
			toasts.show(n.status === 'sent' ? 'Pix confirmado pelo banco' : n.status === 'failed' ? `Pix recusado: ${n.error ?? ''}` : 'Ainda em processamento no banco');
			if (n.status !== 'pending') load();
		} catch (x) {
			toasts.error(x);
		}
	}
	const PIX: Record<Payout['status'], string> = { pending: 'Processando no banco', sent: 'Pix enviado', failed: 'Recusado' };
	const PIXC: Record<Payout['status'], string> = { pending: 'var(--st-agu)', sent: 'var(--st-conf)', failed: 'var(--st-canc)' };
	async function doPay() {
		busy = true;
		err = '';
		try {
			const r = await post<CommissionClosing[]>('/commissions/closings/pay', { ids: picked, account_id: pay.account, paid_on: pay.on || null });
			toasts.show(`${r.length} ${r.length === 1 ? 'fechamento pago' : 'fechamentos pagos'}: ${brl(r.reduce((s, c) => s + c.total_cents, 0))}`);
			insp = null;
			picked = [];
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível pagar.';
		} finally {
			busy = false;
		}
	}

	async function withReason(title: string, text: string, okLabel: string, url: string, done: string) {
		const reason = await dialog.reason(title, text, okLabel);
		if (reason === null) return;
		busy = true;
		try {
			det = await post<ClosingDetail>(url, { reason });
			toasts.show(done);
			load();
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		} finally {
			busy = false;
		}
	}
	async function sendReceipt() {
		if (!det) return;
		busy = true;
		try {
			const r = await post<{ url: string; queued: boolean }>(`/commissions/closings/${det.id}/receipt`, {});
			link = r.url;
			toasts.show(r.queued ? `Recibo enviado por WhatsApp para ${det.professional_name}` : 'Link do recibo pronto: a profissional não tem celular cadastrado');
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		} finally {
			busy = false;
		}
	}

	// ---- assinatura no app ----
	let sign = $state({ name: '', sig: '' });
	function openSign() {
		sign = { name: '', sig: '' };
		err = '';
		insp = 'sign';
	}
	async function doSign() {
		if (!det) return;
		busy = true;
		err = '';
		try {
			det = await post<ClosingDetail>(`/commissions/closings/${det.id}/sign`, { name: sign.name, signature: sign.sig });
			toasts.show('Recibo assinado');
			insp = 'closing';
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível assinar.';
		} finally {
			busy = false;
		}
	}

	function exportCsv() {
		if (view === 'fechar' && summary) {
			downloadCsv(`comissoes-${summary.from}-${summary.to}.csv`, [
				['Profissional', 'Comissões', 'Bonificações', 'Descontos', 'Vales descontados', 'A pagar', 'Situação'],
				...rows.map((r) => [r.professional_name, (r.commissions_cents / 100).toFixed(2), (r.bonus_cents / 100).toFixed(2), (r.deduction_cents / 100).toFixed(2),
					(r.advances_cents / 100).toFixed(2), (r.total_cents / 100).toFixed(2), r.lines > 0 ? 'A fechar' : r.closed ? `Fechamento nº ${r.closed.number}` : ''])
			]);
		} else if (closings) {
			downloadCsv(`fechamentos-${range?.from}-${range?.to}.csv`, [
				['Nº', 'Profissional', 'De', 'Até', 'Comissões', 'Bonificações', 'Descontos', 'Vales', 'Total', 'Situação', 'Pago em', 'Assinado em'],
				...closings.map((c) => [c.number, c.professional_name, c.period_from, c.period_to, (c.commissions_cents / 100).toFixed(2), (c.bonus_cents / 100).toFixed(2),
					(c.deduction_cents / 100).toFixed(2), (c.advances_cents / 100).toFixed(2), (c.total_cents / 100).toFixed(2), STATUS[c.status], c.paid_on, c.signed_at])
			]);
		}
	}

	const KIND: Record<string, string> = { service: 'Serviço', product: 'Produto', package: 'Venda de pacote', assistant: 'Auxiliar', tip: 'Gorjeta', bonus: 'Bonificação', deduction: 'Desconto' };
	const STATUS: Record<string, string> = { closed: 'Fechado', paid: 'Pago', cancelled: 'Cancelado' };
	const COLOR: Record<string, string> = { closed: 'var(--st-agu)', paid: 'var(--st-fat)', cancelled: 'var(--st-canc)' };
	function lineTitle(l: CommissionLine) {
		if (l.kind === 'bonus' || l.kind === 'deduction') return l.notes;
		if (l.kind === 'tip') return `Gorjeta · comanda nº ${l.order_number}`;
		return `${l.detail.item ?? KIND[l.kind]} · comanda nº ${l.order_number}`;
	}
</script>

{#snippet lineList(lines: CommissionLine[], allowReverse: boolean)}
	{#if !lines.length}
		<p class="sec">Nenhum lançamento.</p>
	{:else}
		<div class="card" style="padding:0 var(--pad)">
			{#each lines as l (l.id)}
				<details class="cm-line">
					<summary>
						<div class="grow">
							{lineTitle(l)}
							<div class="sec" style="font-size:12px">{dateBR(l.competence_on)} · {KIND[l.kind]}{l.client_name ? ` · ${l.client_name}` : ''}</div>
						</div>
						<span class="money" class:neg={l.kind === 'deduction'}>{l.kind === 'deduction' ? '− ' : ''}{brl(l.amount_cents)}</span>
					</summary>
					{#if l.detail.steps?.length}
						<Steps steps={l.detail.steps} />
					{:else if l.kind === 'bonus' || l.kind === 'deduction'}
						<p class="help" style="margin:0 0 8px">Lançado à mão{allowReverse ? '. Enquanto não fechar, dá para estornar.' : '.'}</p>
					{/if}
					{#if l.order_id}<a class="btn ghost" style="margin:6px 0 8px" href="/comandas?id={l.order_id}&aba=billed"><Icon name="rec" />Ver comanda</a>{/if}
					{#if allowReverse && canEdit && l.status === 'pending' && (l.kind === 'bonus' || l.kind === 'deduction')}
						<button class="btn danger" style="margin:6px 0 8px" onclick={() => reverseLine(l)}><Icon name="undo" />Estornar</button>
					{/if}
				</details>
			{/each}
		</div>
	{/if}
{/snippet}

{#snippet totals(t: { commissions_cents: number; bonus_cents: number; deduction_cents: number; advances_cents: number; total_cents: number })}
	<div class="list card sum">
		<div class="li"><div class="grow">Comissões e gorjetas</div><span class="v money">{brl(t.commissions_cents)}</span></div>
		{#if t.bonus_cents}<div class="li"><div class="grow">Bonificações</div><span class="v money">{brl(t.bonus_cents)}</span></div>{/if}
		{#if t.deduction_cents}<div class="li"><div class="grow">Descontos</div><span class="v money">− {brl(t.deduction_cents)}</span></div>{/if}
		{#if t.advances_cents}<div class="li"><div class="grow">Vales</div><span class="v money">− {brl(t.advances_cents)}</span></div>{/if}
		<div class="li tot"><div class="grow">A pagar</div><span class="v money">{brl(t.total_cents)}</span></div>
	</div>
{/snippet}

<Page title="Comissões" subtitle={range ? `Período: ${range.label}` : ''}>
	{#snippet actions()}
		<span class="sp"></span>
		<Seg label="Visão" bind:value={view} options={[['fechar', 'A fechar'], ['fechamentos', 'Fechamentos'], ['metas', 'Metas'], ['ranking', 'Ranking']]} />
		{#if canEdit && view !== 'metas' && view !== 'ranking'}<button class="btn" onclick={() => openAdj()}><Icon name="plus" />Bonificação ou desconto</button>{/if}
	{/snippet}
	{#snippet hero()}
		{#if range}
			<div class="row-flex" style="gap:8px;flex-wrap:wrap">
				{#if view !== 'metas'}<Seg label="Período" bind:value={part} options={[['mes', 'Mês'], ['q1', '1ª quinzena'], ['q2', '2ª quinzena']]} />{/if}
				<div class="row-flex" style="gap:4px">
					<button class="btn icon" onclick={() => shift(-1)} aria-label="Mês anterior"><Icon name="l" /></button>
					<span style="min-width:130px;text-align:center;font-weight:600">{MONTHS[Number(month.slice(5)) - 1]} {month.slice(0, 4)}</span>
					<button class="btn icon" onclick={() => shift(1)} aria-label="Próximo mês"><Icon name="r" /></button>
				</div>
			</div>
		{/if}
	{/snippet}

	{#if failed}
		<Empty text="Não foi possível carregar as comissões. Verifique a conexão.">
			<button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button>
		</Empty>
	{:else if view === 'ranking'}
		{#if range}<RankingView from={range.from} to={range.to} label={range.label} />{/if}
	{:else if view === 'metas'}
		{#if month}<GoalsView {month} label={`${MONTHS[Number(month.slice(5)) - 1]} de ${month.slice(0, 4)}`} {pros} />{/if}
	{:else if view === 'fechar'}
		{#if !summary}
			<div class="skeleton" style="height:300px"></div>
		{:else if !rows.length}
			<Empty text="Nenhuma profissional recebe comissão. Marque “Recebe comissão” no cadastro da equipe.">
				<a class="btn" href="/equipe"><Icon name="users" />Abrir equipe</a>
			</Empty>
		{:else}
			<div class="fin-bar">
				<span class="sec grow">Clique numa profissional para ver a conta de cada comanda antes de fechar.</span>
				<button class="btn" onclick={exportCsv}><Icon name="down" />Exportar</button>
				{#if special}
					<button class="btn pri" disabled={busy || !picked.length} onclick={() => closeFor(picked)}><Icon name="check" />Fechar selecionadas{picked.length ? ` (${picked.length})` : ''}</button>
				{/if}
			</div>
			<table class="tbl">
				<thead>
					<tr>
						{#if special}
							<th style="width:36px">
								<input type="checkbox" aria-label="Selecionar todas" checked={openRows.length > 0 && picked.length === openRows.length}
									onchange={(e) => (picked = e.currentTarget.checked ? openRows.map((r) => r.professional_id) : [])} />
							</th>
						{/if}
						<th>Profissional</th>
						<th class="num">Comissões</th>
						<th class="num opt">Bônus − descontos</th>
						<th class="num opt">Vales</th>
						<th class="num">A pagar</th>
						<th>Situação</th>
					</tr>
				</thead>
				<tbody>
					{#each rows as r (r.professional_id)}
						{@const closable = r.lines > 0}
						{@const v = closable || !r.closed ? r : r.closed}
						<tr onclick={() => (!closable && r.closed ? openClosing(r.closed.id) : openSim(r.professional_id))} aria-selected={picked.includes(r.professional_id)}>
							{#if special}
								<td onclick={(e) => e.stopPropagation()}>
									{#if closable}<input type="checkbox" aria-label="Selecionar {r.professional_name}" checked={picked.includes(r.professional_id)} onchange={() => toggle(r.professional_id)} />{/if}
								</td>
							{/if}
							<td>
								{r.professional_name}
								<div class="sec" style="font-size:12px">{closable ? `${r.lines} ${r.lines === 1 ? 'lançamento' : 'lançamentos'} a fechar` : r.closed ? `Fechamento nº ${r.closed.number}` : 'Sem movimento'}</div>
							</td>
							<td class="num money">{brl(v.commissions_cents)}</td>
							<td class="num money opt">{v.bonus_cents || v.deduction_cents ? brl(v.bonus_cents - v.deduction_cents) : '—'}</td>
							<td class="num money opt">
								{v.advances_cents ? `− ${brl(v.advances_cents)}` : '—'}
								{#if r.advances_open_cents > r.advances_cents}<div class="sec" style="font-size:12px">{brl(r.advances_open_cents - r.advances_cents)} fica para depois</div>{/if}
							</td>
							<td class="num money" style="font-weight:600">{brl(v.total_cents)}</td>
							<td>
								{#if closable}
									<span class="tag"><i style="background:var(--st-agu)"></i>A fechar</span>
									{#if r.closed}<div class="sec" style="font-size:12px">Chegou depois do nº {r.closed.number}</div>{/if}
								{:else if r.closed}<span class="tag"><i style="background:{COLOR[r.closed.status]}"></i>{STATUS[r.closed.status]}</span>
								{:else}<span class="sec">—</span>{/if}
							</td>
						</tr>
					{/each}
				</tbody>
				<tfoot>
					<tr>
						<td colspan={special ? 2 : 1} class="sec" style="padding:10px var(--pad)">Falta fechar</td>
						<td></td><td class="opt"></td><td class="opt"></td>
						<td class="num money" style="padding:10px var(--pad);font-weight:600">{brl(sumTotal)}</td>
						<td></td>
					</tr>
				</tfoot>
			</table>
			<p class="help" style="margin-top:12px">Vales entram inteiros, do mais antigo para o mais novo, enquanto couberem no valor a receber. O que não couber fica para o próximo fechamento.</p>
		{/if}
	{:else if !closings}
		<div class="skeleton" style="height:300px"></div>
	{:else if !closings.length}
		<Empty text="Nenhum fechamento neste período.">
			<button class="btn" onclick={() => (view = 'fechar')}>Ver o que falta fechar</button>
		</Empty>
	{:else}
		<div class="fin-bar">
			<span class="sec grow">{payable.length ? `${payable.length} aguardando pagamento` : 'Tudo pago'}</span>
			<button class="btn" onclick={exportCsv}><Icon name="down" />Exportar</button>
			{#if special}
				<button class="btn pri" disabled={!pickedClosings.length} onclick={() => openPay(picked)}><Icon name="wallet" />Pagar selecionados{picked.length ? ` (${picked.length})` : ''}</button>
			{/if}
		</div>
		<table class="tbl">
			<thead>
				<tr>
					{#if special}
						<th style="width:36px">
							<input type="checkbox" aria-label="Selecionar todos" checked={payable.length > 0 && picked.length === payable.length}
								onchange={(e) => (picked = e.currentTarget.checked ? payable.map((c) => c.id) : [])} />
						</th>
					{/if}
					<th>Nº</th>
					<th>Profissional</th>
					<th class="opt">Período</th>
					<th class="num">Total</th>
					<th>Situação</th>
					<th class="opt">Recibo</th>
				</tr>
			</thead>
			<tbody>
				{#each closings as c (c.id)}
					<tr onclick={() => openClosing(c.id)} aria-selected={picked.includes(c.id)}>
						{#if special}
							<td onclick={(e) => e.stopPropagation()}>
								{#if c.status === 'closed'}<input type="checkbox" aria-label="Selecionar nº {c.number}" checked={picked.includes(c.id)} onchange={() => toggle(c.id)} />{/if}
							</td>
						{/if}
						<td class="num" style="text-align:left">{c.number}</td>
						<td>{c.professional_name}</td>
						<td class="opt">{dateBR(c.period_from)} a {dateBR(c.period_to)}</td>
						<td class="num money" style="font-weight:600">{brl(c.total_cents)}</td>
						<td><span class="tag"><i style="background:{COLOR[c.status]}"></i>{STATUS[c.status]}{c.paid_on ? ` ${dateBR(c.paid_on).slice(0, 5)}` : ''}</span></td>
						<td class="opt">{#if c.signed_at}<span class="tag"><Icon name="check" />Assinado</span>{:else}<span class="sec">Aguardando</span>{/if}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
	{#if view === 'fechamentos' && special && batches?.items.length}
		<h3 class="lh" style="margin-top:24px">Lotes de Pix</h3>
		<div class="list card">
			{#each batches.items.slice(0, 8) as b (b.id)}
				<div class="li">
					<Icon name="pix" />
					<div class="grow">Lote nº {b.number} · {b.account_name}<small>{dateTimeBR(b.created_at)}{b.created_by_name ? ` · ${b.created_by_name}` : ''} · {b.sent} {b.sent === 1 ? 'enviado' : 'enviados'}{b.pending ? ` · ${b.pending} processando` : ''}{b.failed ? ` · ${b.failed} ${b.failed === 1 ? 'recusado' : 'recusados'}` : ''}</small></div>
					<span class="v money">{brl(b.sent_cents)}{b.sent_cents !== b.total_cents ? ` de ${brl(b.total_cents)}` : ''}</span>
				</div>
			{/each}
		</div>
	{/if}
	{#if view === 'fechamentos' && me && !special}
		<h3 class="lh" style="margin-top:24px">Sua chave Pix para receber</h3>
		<div class="card" style="padding:12px var(--pad)"><PixKeyForm professionalId={me} self /></div>
	{/if}
</Page>

<Inspector open={insp === 'sim'} title={sim?.professional_name ?? 'Simulação'} subtitle={range ? `A fechar · ${range.label}` : ''} onclose={() => (insp = null)}>
	{#if insp === 'sim'}
		{#if !sim}
			<div class="skeleton" style="height:240px"></div>
		{:else}
			{@render totals(sim)}
			{#if sim.advances.length}
				<h3 class="cap" style="margin:16px 0 6px">Vales</h3>
				<div class="list card">
					{#each sim.advances as a (a.id)}
						<div class="li">
							<div class="grow">{a.description}<small>{dateBR(a.competence_on)} · {sim.advances_taken.includes(a.id) ? 'desconta agora' : 'fica para o próximo'}</small></div>
							<span class="v money" class:sec={!sim.advances_taken.includes(a.id)}>− {brl(a.amount_cents)}</span>
						</div>
					{/each}
				</div>
			{/if}
			<h3 class="cap" style="margin:16px 0 6px">Lançamentos ({sim.lines.length})</h3>
			{@render lineList(sim.lines, true)}
			<p class="help" style="margin-top:12px">
				Regras desta profissional: base pela data {sim.rules.basis === 'receipt' ? 'do recebimento' : 'do faturamento'}{sim.rules.deduct_card_fees ? ', desconta taxa do cartão' : ''}{sim.rules.admin_fee_bp ? `, taxa administrativa de ${sim.rules.admin_fee_bp / 100}%` : ''}{sim.rules.courtesy_pays ? ', cortesia paga comissão' : ''}.
				{#if session.can('settings', 'edit')}<a href="/ajustes/comissoes?profissional={sim.professional_id}">Mudar regras</a>{/if}
			</p>
			<div class="row-flex" style="margin-top:12px;flex-wrap:wrap">
				{#if special && (sim.lines.length || sim.advances_taken.length)}
					<button class="btn pri" disabled={busy} onclick={() => closeFor([sim!.professional_id])}><Icon name="check" />Fechar {brl(sim.total_cents)}</button>
				{/if}
				{#if canEdit}<button class="btn" onclick={() => openAdj(sim!.professional_id)}><Icon name="plus" />Bonificação ou desconto</button>{/if}
			</div>
		{/if}
	{/if}
</Inspector>

<Inspector open={insp === 'closing'} title={det ? `Fechamento nº ${det.number}` : 'Fechamento'} subtitle={det ? `${det.professional_name} · ${dateBR(det.period_from)} a ${dateBR(det.period_to)}` : ''} onclose={() => (insp = null)}>
	{#if insp === 'closing'}
		{#if !det}
			<div class="skeleton" style="height:240px"></div>
		{:else}
			{@const d = det}
			<div class="row-flex" style="gap:6px;margin-bottom:12px;flex-wrap:wrap">
				<span class="tag"><i style="background:{COLOR[d.status]}"></i>{STATUS[d.status]}</span>
				{#if d.paid_on}<span class="sec">Pago em {dateBR(d.paid_on)}{d.account_name ? ` · ${d.account_name}` : ''}</span>{/if}
				{#if d.cancel_reason}<span class="sec">Motivo: {d.cancel_reason}</span>{/if}
			</div>
			{@render totals(d)}
			{#if d.advances.length}
				<h3 class="cap" style="margin:16px 0 6px">Vales descontados</h3>
				<div class="list card">
					{#each d.advances as a (a.id)}<div class="li"><div class="grow">{a.description}<small>{dateBR(a.competence_on)}</small></div><span class="v money">− {brl(a.amount_cents)}</span></div>{/each}
				</div>
			{/if}
			<h3 class="cap" style="margin:16px 0 6px">Lançamentos ({d.lines.length})</h3>
			{@render lineList(d.lines, false)}

			{#if detPix.length}
				<h3 class="cap" style="margin:16px 0 6px">Pix</h3>
				<div class="list card">
					{#each detPix as px (px.id)}
						<div class="li">
							<div class="grow">{brl(px.amount_cents)} para {px.key}
								<small><span class="tag"><i style="background:{PIXC[px.status]}"></i>{PIX[px.status]}</span> Lote nº {px.batch_number} · {px.sent_at ? dateTimeBR(px.sent_at) : dateTimeBR(px.created_at)}{px.error ? ` · ${px.error}` : ''}</small>
								{#if px.end_to_end_id}<small class="e2e">Código do Pix: {px.end_to_end_id}</small>{/if}
							</div>
							{#if px.status === 'pending' && special}<button class="btn ghost" onclick={() => checkPix(px)}><Icon name="refresh" />Conferir</button>{/if}
						</div>
					{/each}
				</div>
			{/if}

			<h3 class="cap" style="margin:16px 0 6px">Recibo</h3>
			{#if d.signed_at}
				<div class="card" style="padding:12px var(--pad)">
					{#if d.signature_svg}<svg class="sig-view" viewBox="0 0 600 200" aria-label="Assinatura"><path d={d.signature_svg} /></svg>{/if}
					<div>Assinado por <b>{d.signed_name}</b> em {dateTimeBR(d.signed_at)}{d.signed_ip ? ` · IP ${d.signed_ip}` : ''}</div>
					<div class="hash">Código do documento: {d.content_hash}</div>
					{#if d.content_hash !== d.current_hash}<div class="banner err" role="alert" style="margin-top:8px">O fechamento mudou depois da assinatura. Peça uma nova assinatura.</div>{/if}
				</div>
			{:else}
				<p class="sec">Ainda não assinado.{d.status !== 'cancelled' ? ' Envie o link para a profissional conferir e assinar pelo celular.' : ''}</p>
			{/if}
			{#if link}
				<div class="row-flex" style="margin-top:8px">
					<input class="inp grow" readonly value={link} aria-label="Link do recibo" />
					<button class="btn" onclick={() => navigator.clipboard.writeText(link).then(() => toasts.show('Link copiado'))}><Icon name="copy" />Copiar</button>
					<a class="btn" href={link.replace(/^https:\/\/[^/]+/, '')} target="_blank" rel="noopener">Abrir</a>
				</div>
			{/if}

			<div class="row-flex" style="margin-top:16px;flex-wrap:wrap">
				{#if d.status === 'closed' && special}<button class="btn pri" onclick={() => openPay([d.id])}><Icon name="wallet" />Pagar {brl(d.total_cents)}</button>{/if}
				{#if d.status !== 'cancelled' && !d.signed_at && me === d.professional_id}<button class="btn pri" onclick={openSign}><Icon name="edit" />Assinar</button>{/if}
				{#if d.status !== 'cancelled' && special}<button class="btn" disabled={busy} onclick={sendReceipt}><Icon name="send" />{d.signed_at ? 'Link do recibo' : 'Enviar para assinar'}</button>{/if}
				{#if d.status === 'paid' && special && !detPix.some((x) => x.status === 'sent')}
					<button class="btn" disabled={busy} onclick={() => withReason('Desfazer pagamento?', 'A saída no financeiro é cancelada e o fechamento volta a aguardar pagamento.', 'Desfazer', `/commissions/closings/${d.id}/unpay`, 'Pagamento desfeito')}>
						<Icon name="undo" />Desfazer pagamento
					</button>
				{/if}
				{#if d.status === 'closed' && special}
					<button class="btn danger" disabled={busy} onclick={() => withReason('Cancelar o fechamento?', 'Os lançamentos voltam para “A fechar” e os vales ficam livres.', 'Cancelar fechamento', `/commissions/closings/${d.id}/cancel`, 'Fechamento cancelado')}>
						<Icon name="trash" />Cancelar
					</button>
				{/if}
			</div>
		{/if}
	{/if}
</Inspector>

<Inspector open={insp === 'adj'} title="Bonificação ou desconto" onclose={() => (insp = null)}>
	{#if insp === 'adj'}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); saveAdj(); }}>
			<Seg label="Tipo" bind:value={adj.kind} options={[['bonus', 'Bonificação'], ['deduction', 'Desconto']]} />
			<Field label="Profissional" id="adj-p">
				<select id="adj-p" class="inp" bind:value={adj.pro}>
					<option value="">Escolha</option>
					{#each pros as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
				</select>
			</Field>
			<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
				<Field label="Valor (R$)" id="adj-v"><Money id="adj-v" bind:value={adj.amount} /></Field>
				<Field label="Data" id="adj-d" help="Define o período"><input id="adj-d" type="date" class="inp" bind:value={adj.on} /></Field>
			</div>
			<Field label="Motivo" id="adj-n"><input id="adj-n" class="inp" bind:value={adj.notes} placeholder={adj.kind === 'bonus' ? 'Ex.: Meta de vendas batida' : 'Ex.: Produto quebrado'} maxlength="200" /></Field>
			<p class="help">{adj.kind === 'bonus' ? 'Soma no próximo fechamento.' : 'Sai do próximo fechamento.'} Vales em dinheiro se lançam no Financeiro como “Vale” e são descontados sozinhos.</p>
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div><button class="btn pri" disabled={busy || !adj.pro || !adj.amount}>Salvar</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'pay'} title="Pagar comissões" onclose={() => (insp = null)}>
	{#if insp === 'pay'}
		{@const sel = (closings ?? []).filter((c) => picked.includes(c.id))}
		{@const fromDet = det && picked.length === 1 && det.id === picked[0] && !sel.length ? [det] : []}
		{@const all = sel.length ? sel : fromDet}
		{#if pixDone}
			<div class="stack">
				<div class="list card">
					{#each pixDone as px (px.id)}
						<div class="li">
							<div class="grow">{px.professional_name}
								<small><span class="tag"><i style="background:{PIXC[px.status]}"></i>{PIX[px.status]}</span> Nº {px.closing_number}{px.error ? ` · ${px.error}` : ''}</small>
							</div>
							<span class="v money">{brl(px.amount_cents)}</span>
						</div>
					{/each}
				</div>
				<p class="help">Cada Pix enviado baixa o fechamento e lança a saída em Comissões. A profissional recebe o aviso no WhatsApp. Recusados continuam a pagar: corrija a chave em Equipe e envie de novo.</p>
				<div><button class="btn" onclick={() => (insp = null)}>Fechar</button></div>
			</div>
		{:else}
			<Seg label="Como pagar" bind:value={payMode} options={[['pix', 'Enviar Pix agora'], ['manual', 'Registrar pagamento feito']]} />
			{#if payMode === 'pix'}
				{#if !preview}
					<div class="skeleton" style="height:200px"></div>
				{:else}
					{@const ok = preview.items.filter((i) => !i.blocked)}
					<form class="stack" onsubmit={(e) => { e.preventDefault(); doPix(); }}>
						<div class="total" style="font-size:36px">{brl(preview.total_cents)}</div>
						<div class="list card">
							{#each preview.items as it (it.closing_id)}
								<div class="li" class:dim={!!it.blocked}>
									<div class="grow">{it.professional_name}
										<small>{#if it.blocked}Fica de fora: {it.blocked}{:else}{it.key?.key_type_label}: {it.key?.masked}{it.key?.holder_name ? ` · ${it.key.holder_name}` : ''}{/if}</small>
										{#if it.key_recent && !it.blocked}<small class="warn-t"><Icon name="alert" /> Chave trocada nas últimas 24 h: confirme com a profissional</small>{/if}
									</div>
									<span class="v money">{brl(it.amount_cents)}</span>
								</div>
							{/each}
						</div>
						<Field label="Sai da conta" id="pix-a" help="Conta do banco ligado ao Mayas para enviar Pix.">
							<select id="pix-a" class="inp" bind:value={pay.account}>{#each accounts.filter((a) => a.kind === 'bank') as a (a.id)}<option value={a.id}>{a.name} · {brl(a.balance_cents)}</option>{/each}</select>
						</Field>
						{#if preview.simulated}<p class="help">Modo de teste: o banco ainda não foi conectado, então os Pix são simulados (nenhum dinheiro sai). O resto do fluxo é o real.</p>{/if}
						{#if err}<div class="banner err" role="alert">{err}</div>{/if}
						<div><button class="btn pri" disabled={busy || !ok.length || !pay.account}><Icon name="pix" />Enviar {ok.length} {ok.length === 1 ? 'Pix' : 'Pix'} · {brl(preview.total_cents)}</button></div>
					</form>
				{/if}
			{:else}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); doPay(); }}>
					<div class="total" style="font-size:36px">{brl(all.reduce((s, c) => s + c.total_cents, 0))}</div>
					<div class="list card">
						{#each all as c (c.id)}<div class="li"><div class="grow">{c.professional_name}<small>Nº {c.number}</small></div><span class="v money">{brl(c.total_cents)}</span></div>{/each}
					</div>
					<Field label="Sai da conta" id="pay-a">
						<select id="pay-a" class="inp" bind:value={pay.account}>{#each accounts as a (a.id)}<option value={a.id}>{a.name} · {brl(a.balance_cents)}</option>{/each}</select>
					</Field>
					<Field label="Data do pagamento" id="pay-d"><input id="pay-d" type="date" class="inp" bind:value={pay.on} max={today} /></Field>
					<p class="help">Cada fechamento vira uma despesa paga na categoria Comissões. Um fechamento pago não pode ser pago de novo.</p>
					{#if err}<div class="banner err" role="alert">{err}</div>{/if}
					<div><button class="btn pri" disabled={busy || !pay.account || !all.length}><Icon name="check" />Confirmar pagamento</button></div>
				</form>
			{/if}
		{/if}
	{/if}
</Inspector>

<Inspector open={insp === 'sign'} title="Assinar recibo" subtitle={det ? `Nº ${det.number} · ${brl(det.total_cents)}` : ''} onclose={() => (insp = 'closing')}>
	{#if insp === 'sign' && det}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); doSign(); }}>
			<p>Confira os lançamentos antes de assinar. Ao assinar, você confirma que recebeu ou vai receber {brl(det.total_cents)} referentes a {dateBR(det.period_from)} a {dateBR(det.period_to)}.</p>
			<Field label="Seu nome completo" id="sg-n"><input id="sg-n" class="inp" bind:value={sign.name} autocomplete="name" /></Field>
			<SignaturePad bind:value={sign.sig} />
			{#if err}<div class="banner err" role="alert">{err}</div>{/if}
			<div><button class="btn pri" disabled={busy || !sign.sig || sign.name.trim().length < 3}>Assinar</button></div>
		</form>
	{/if}
</Inspector>

<style>
	.li.dim { opacity: 0.55; }
	.e2e { overflow-wrap: anywhere; font-family: ui-monospace, monospace; font-size: 11px; }
	.warn-t { color: color-mix(in srgb, var(--st-agu) 70%, var(--text)); display: flex; gap: 4px; align-items: center; }
</style>
