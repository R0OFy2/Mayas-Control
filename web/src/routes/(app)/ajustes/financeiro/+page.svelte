<script lang="ts">
	// Configurações do financeiro (FN-02, FN-06, FN-07): contas, formas de
	// pagamento com taxas e prazos, categorias, regras do caixa e chave Pix.
	import { ApiError, del, get, post, put } from '#lib/api/client.ts';
	import type { DreGroup, Account, FinCategory, FinSettings, PaymentMethod } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, pct } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Money from '#lib/ui/Money.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	let accounts = $state<Account[]>([]);
	let methods = $state<PaymentMethod[]>([]);
	let categories = $state<FinCategory[]>([]);
	let cfg = $state<FinSettings | null>(null);
	const canEdit = $derived(session.can('finance', 'edit'));
	const canRules = $derived(session.can('settings', 'edit'));

	$effect(() => {
		get<Account[]>('/finance/accounts').then((v) => (accounts = v)).catch(() => {});
		get<PaymentMethod[]>('/finance/payment-methods?all=true').then((v) => (methods = v)).catch(() => {});
		get<FinCategory[]>('/finance/categories').then((v) => (categories = v)).catch(() => {});
		get<FinSettings>('/finance/settings').then((v) => (cfg = v)).catch(() => {});
	});

	const KINDS: Record<string, string> = { cash: 'Caixa (gaveta)', bank: 'Banco', acquirer: 'Maquininha', other: 'Outra' };
	const MKINDS: Record<string, string> = {
		cash: 'Dinheiro', pix: 'Pix', debit: 'Débito', credit: 'Crédito', voucher: 'Vale/voucher', transfer: 'Transferência', exchange: 'Permuta', other: 'Outra'
	};

	let insp = $state<'account' | 'method' | 'category' | null>(null);
	const form = new FormState();

	// ---- contas ----
	let acc = $state({ id: '', name: '', kind: 'bank', opening_cents: 0, active: true, ledger_code: '' });
	function editAccount(a?: Account) {
		acc = a ? { id: a.id, name: a.name, kind: a.kind, opening_cents: a.opening_cents, active: a.active, ledger_code: a.ledger_code ?? '' } : { id: '', name: '', kind: 'bank', opening_cents: 0, active: true, ledger_code: '' };
		insp = 'account';
	}
	async function saveAccount() {
		const body = { name: acc.name, kind: acc.kind, opening_cents: acc.opening_cents, active: acc.active, ledger_code: acc.ledger_code.trim() };
		const r = await form.run(() => (acc.id ? put<Account[]>(`/finance/accounts/${acc.id}`, body) : post<Account[]>('/finance/accounts', body)), 'Conta salva');
		if (r) {
			accounts = r;
			insp = null;
		}
	}
	async function removeAccount() {
		if (!(await dialog.confirm(`Excluir a conta ${acc.name}?`, 'Só é possível se ela não tiver lançamentos.', 'Excluir'))) return;
		const r = await form.run(() => del(`/finance/accounts/${acc.id}`), 'Conta excluída');
		if (r !== undefined) {
			accounts = accounts.filter((a) => a.id !== acc.id);
			insp = null;
		}
	}

	// ---- formas ----
	type MDraft = { id: string; name: string; kind: string; settle_days: number; max_installments: number; auto_settle: boolean; account_id: string; active: boolean; sort_order: number; fees: { n: number; pct: string }[] };
	let m = $state<MDraft>({ id: '', name: '', kind: 'credit', settle_days: 30, max_installments: 1, auto_settle: true, account_id: '', active: true, sort_order: 0, fees: [] });
	function editMethod(x?: PaymentMethod) {
		m = x
			? {
					id: x.id, name: x.name, kind: x.kind, settle_days: x.settle_days, max_installments: x.max_installments, auto_settle: x.auto_settle,
					account_id: x.account_id ?? '', active: x.active, sort_order: x.sort_order,
					fees: x.fees.map(([n, bp]) => ({ n, pct: (bp / 100).toLocaleString('pt-BR') }))
				}
			: { id: '', name: '', kind: 'credit', settle_days: 30, max_installments: 1, auto_settle: true, account_id: accounts.find((a) => a.kind === 'bank')?.id ?? '', active: true, sort_order: methods.length + 1, fees: [{ n: 1, pct: '' }] };
		insp = 'method';
	}
	async function saveMethod() {
		const fees = m.fees
			.filter((f) => f.pct.trim())
			.map((f) => [Number(f.n), Math.round(Number(f.pct.replace(',', '.')) * 100)] as [number, number]);
		if (fees.some(([n, bp]) => !Number.isFinite(bp) || !n)) return toasts.error('Taxa inválida. Use números como 3,2.');
		const body = { name: m.name, kind: m.kind, fees, settle_days: m.settle_days, max_installments: m.max_installments, auto_settle: m.auto_settle, account_id: m.account_id || null, active: m.active, sort_order: m.sort_order };
		const r = await form.run(() => (m.id ? put<PaymentMethod[]>(`/finance/payment-methods/${m.id}`, body) : post<PaymentMethod[]>('/finance/payment-methods', body)), 'Forma de pagamento salva');
		if (r) {
			methods = r;
			insp = null;
		}
	}
	const feeText = (x: PaymentMethod) =>
		x.fees.length ? x.fees.map(([n, bp], i) => `${n}${x.fees[i + 1] ? `–${x.fees[i + 1]![0] - 1}` : x.max_installments > n ? `–${x.max_installments}` : ''}× ${pct(bp)}`).join(' · ') : 'Sem taxa';

	// ---- categorias ----
	let newCat = $state({ in: '', out: '' });
	async function addCategory(direction: 'in' | 'out') {
		const name = newCat[direction].trim();
		if (!name) return;
		const r = await form.run(() => post<FinCategory[]>('/finance/categories', { direction, name }), 'Categoria criada');
		if (r) {
			categories = r;
			newCat[direction] = '';
		}
	}
	async function renameCategory(c: FinCategory, name: string) {
		if (!name.trim() || name === c.name) return;
		const r = await form.run(() => put<FinCategory[]>(`/finance/categories/${c.id}`, { direction: c.direction, name, parent_id: c.parent_id, active: c.active }), 'Categoria renomeada');
		if (r) categories = r;
	}
	async function toggleCategory(c: FinCategory) {
		const r = await form.run(() => put<FinCategory[]>(`/finance/categories/${c.id}`, { direction: c.direction, name: c.name, parent_id: c.parent_id, active: !c.active }));
		if (r) categories = r;
	}
	async function removeCategory(c: FinCategory) {
		try {
			await del(`/finance/categories/${c.id}`);
			categories = categories.filter((x) => x.id !== c.id);
			toasts.show('Categoria excluída');
		} catch (e) {
			toasts.error(e instanceof ApiError ? e.message : e);
		}
	}

	// ---- plano de contas (FN-10/FN-11) ----
	const GROUPS: Record<string, [DreGroup, string][]> = {
		in: [['revenue', 'Receita de serviços e produtos'], ['other_in', 'Outras receitas'], ['none', 'Fora da DRE']],
		out: [['deduction', 'Dedução da receita (impostos sobre venda)'], ['cost', 'Custo do que foi vendido'], ['expense', 'Despesa'], ['other_out', 'Outras saídas (juros, empréstimos)'], ['none', 'Fora da DRE']]
	};
	const GROUP_LABEL: Record<DreGroup, string> = {
		revenue: 'Receita', other_in: 'Outras receitas', deduction: 'Dedução', cost: 'Custo', expense: 'Despesa', other_out: 'Outras saídas', none: 'Fora da DRE'
	};
	let cd = $state<{ c: FinCategory | null; dre_group: DreGroup; fixed: boolean; ledger_code: string }>({ c: null, dre_group: 'expense', fixed: false, ledger_code: '' });
	function editPlan(c: FinCategory) {
		cd = { c, dre_group: c.dre_group, fixed: c.fixed, ledger_code: c.ledger_code ?? '' };
		insp = 'category';
	}
	async function savePlan() {
		const c = cd.c;
		if (!c) return;
		const body = { direction: c.direction, name: c.name, parent_id: c.parent_id, active: c.active, dre_group: cd.dre_group, fixed: cd.dre_group === 'expense' && cd.fixed, ledger_code: cd.ledger_code.trim() };
		const r = await form.run(() => put<FinCategory[]>(`/finance/categories/${c.id}`, body), 'Categoria salva');
		if (r) {
			categories = r;
			insp = null;
		}
	}

	// ---- regras ----
	async function saveRules() {
		if (!cfg) return;
		const r = await form.run(() => put<FinSettings>('/finance/settings', cfg), 'Regras salvas');
		if (r) cfg = r;
	}
</script>

<Page title="Financeiro" subtitle="Contas, formas de pagamento, categorias e regras do caixa">
	<div class="settings-list">
		<div>
			<div class="lh">Contas</div>
			<div class="list card">
				{#each accounts as a (a.id)}
					<button class="li" onclick={() => canEdit && editAccount(a)} disabled={!canEdit}>
						<span class="grow">{a.name}<small>{KINDS[a.kind]}{a.active ? '' : ' · inativa'}</small></span>
						<span class="v money">{brl(a.balance_cents)}</span>
						{#if canEdit}<Icon name="r" />{/if}
					</button>
				{/each}
			</div>
			{#if canEdit}<button class="btn" style="margin-top:8px" onclick={() => editAccount()}><Icon name="plus" />Nova conta</button>{/if}
		</div>

		<div>
			<div class="lh">Formas de pagamento</div>
			<div class="list card">
				{#each methods as x (x.id)}
					<button class="li" onclick={() => canEdit && editMethod(x)} disabled={!canEdit}>
						<span class="grow">{x.name}<small>{MKINDS[x.kind]} · {feeText(x)} · {x.settle_days ? `recebe em ${x.settle_days} dias` : 'na hora'}{x.max_installments > 1 ? ` · até ${x.max_installments}×` : ''}{x.active ? '' : ' · inativa'}</small></span>
						{#if canEdit}<Icon name="r" />{/if}
					</button>
				{/each}
			</div>
			{#if canEdit}<button class="btn" style="margin-top:8px" onclick={() => editMethod()}><Icon name="plus" />Nova forma</button>{/if}
		</div>

		<div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(260px,1fr));gap:16px">
			{#each [['in', 'Categorias de receita'], ['out', 'Categorias de despesa']] as const as [dir, label] (dir)}
				<div>
					<div class="lh">{label}</div>
					<div class="list card">
						{#each categories.filter((c) => c.direction === dir) as c (c.id)}
							<div class="li">
								<input class="inp grow" style="border:0;background:transparent;padding-left:0" value={c.name} disabled={!canEdit} aria-label="Nome da categoria"
									onchange={(e) => renameCategory(c, e.currentTarget.value)} />
								<button class="btn ghost sm" onclick={() => editPlan(c)} disabled={!canEdit} title="Linha da DRE e código contábil">{GROUP_LABEL[c.dre_group]}{c.fixed ? ' fixa' : ''}{c.ledger_code ? ` · ${c.ledger_code}` : ''}</button>
								{#if c.system_key}<span class="tag" title="Usada pelo sistema">Sistema</span>
								{:else if canEdit}
									<input type="checkbox" class="sw" checked={c.active} onchange={() => toggleCategory(c)} aria-label="Ativa" />
									{#if !c.uses}<button class="btn icon ghost" onclick={() => removeCategory(c)} aria-label="Excluir {c.name}"><Icon name="trash" /></button>{/if}
								{/if}
							</div>
						{/each}
						{#if canEdit}
							<form class="li" onsubmit={(e) => { e.preventDefault(); addCategory(dir); }}>
								<input class="inp grow" placeholder="Nova categoria" bind:value={newCat[dir]} aria-label="Nova categoria" />
								<button class="btn icon" aria-label="Adicionar"><Icon name="plus" /></button>
							</form>
						{/if}
					</div>
				</div>
			{/each}
		</div>

		{#if cfg}
			<div>
				<div class="lh">Regras do caixa</div>
				<div class="list card" style="padding:4px 16px">
					<label class="sw-row"><span>Receber nas comandas só com caixa aberto</span><input type="checkbox" class="sw" bind:checked={cfg.require_open_cash} disabled={!canRules} /></label>
					<label class="sw-row"><span>Fechamento cego<small class="help" style="display:block">O operador informa o contado antes de ver o esperado</small></span><input type="checkbox" class="sw" bind:checked={cfg.blind_close} disabled={!canRules} /></label>
					<label class="sw-row"><span>Vários caixas abertos ao mesmo tempo<small class="help" style="display:block">Um por operador. Desligado: caixa único na unidade</small></span><input type="checkbox" class="sw" bind:checked={cfg.multiple_cash} disabled={!canRules} /></label>
					<label class="sw-row"><span>Conferido só muda com permissão especial</span><input type="checkbox" class="sw" bind:checked={cfg.lock_checked} disabled={!canRules} /></label>
					<div class="sw-row"><label for="bd">Lançar com data retroativa até (dias)<small class="help" style="display:block">Mais que isso exige permissão especial</small></label><input id="bd" type="number" min="0" max="365" class="inp" style="width:90px;text-align:right" bind:value={cfg.backdate_days} disabled={!canRules} /></div>
				</div>
			</div>
			<div>
				<div class="lh">Pix</div>
				<div class="list card" style="padding:12px 16px">
					<Field label="Chave Pix do salão" id="pk" help="Usada no QR da cobrança na comanda."><input id="pk" class="inp" bind:value={cfg.pix_key} placeholder="CNPJ, e-mail, telefone ou chave aleatória" disabled={!canRules} /></Field>
					<p class="help" style="margin:8px 0 0">
						Banco conectado: <b>{cfg.pix_simulated ? 'nenhum (modo simulado)' : cfg.pix_provider}</b>.
						{cfg.pix_simulated ? 'O QR é gerado com a sua chave, mas a baixa automática só funciona depois de conectar o banco. Até lá, confirme o pagamento na comanda.' : 'Pagamentos confirmados pelo banco dão baixa sozinhos.'}
					</p>
				</div>
			</div>
			{#if canRules}<div><button class="btn pri" disabled={form.busy} onclick={saveRules}>Salvar regras</button></div>{/if}
		{/if}
	</div>
</Page>

<Inspector open={insp === 'account'} title={acc.id ? acc.name : 'Nova conta'} onclose={() => (insp = null)}>
	{#if insp === 'account'}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); saveAccount(); }}>
			<Field label="Nome" id="ac-n" error={form.errors.name}><input id="ac-n" class="inp" bind:value={acc.name} placeholder="Ex.: Itaú PJ, Cofre" /></Field>
			<Field label="Tipo" id="ac-k">
				<select id="ac-k" class="inp" bind:value={acc.kind}>{#each Object.entries(KINDS) as [k, l] (k)}<option value={k}>{l}</option>{/each}</select>
			</Field>
			<Field label="Saldo inicial (R$)" id="ac-o" help="Saldo no dia em que começou a usar o sistema"><Money id="ac-o" bind:value={acc.opening_cents} /></Field>
			<Field label="Código no plano de contas" id="ac-l" error={form.errors.ledger_code} help="Opcional. Vai na exportação para o contador."><input id="ac-l" class="inp" bind:value={acc.ledger_code} placeholder="Ex.: 1.1.1.02" /></Field>
			<label class="sw-row"><span>Ativa</span><input type="checkbox" class="sw" bind:checked={acc.active} /></label>
			<div class="row-flex">
				<button class="btn pri" disabled={form.busy}>Salvar</button>
				{#if acc.id && session.can('finance', 'delete')}<button type="button" class="btn danger" onclick={removeAccount}><Icon name="trash" />Excluir</button>{/if}
			</div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'method'} title={m.id ? m.name : 'Nova forma de pagamento'} onclose={() => (insp = null)}>
	{#if insp === 'method'}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); saveMethod(); }}>
			<Field label="Nome" id="mt-n" error={form.errors.name}><input id="mt-n" class="inp" bind:value={m.name} placeholder="Ex.: Crédito Stone" /></Field>
			<Field label="Tipo" id="mt-k" error={form.errors.kind}>
				<select id="mt-k" class="inp" bind:value={m.kind}>{#each Object.entries(MKINDS) as [k, l] (k)}<option value={k}>{l}</option>{/each}</select>
			</Field>
			{#if m.kind !== 'cash'}
				<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
					<Field label="Recebe em (dias)" id="mt-d" error={form.errors.settle_days}><input id="mt-d" type="number" min="0" max="120" class="inp" bind:value={m.settle_days} /></Field>
					<Field label="Parcelas até" id="mt-p" error={form.errors.max_installments}><input id="mt-p" type="number" min="1" max="24" class="inp" bind:value={m.max_installments} /></Field>
				</div>
				<div class="field">
					<span class="cap">Taxa por número de parcelas</span>
					{#each m.fees as f, i (i)}
						<div class="row-flex">
							<span class="sec" style="min-width:60px">A partir de</span>
							<input class="inp" type="number" min="1" max={m.max_installments} style="width:70px" bind:value={f.n} aria-label="Parcelas" />
							<span class="sec">×</span>
							<input class="inp" inputmode="decimal" style="width:90px;text-align:right" bind:value={f.pct} placeholder="0,00" aria-label="Taxa em %" />
							<span class="sec">%</span>
							<button type="button" class="btn icon ghost" onclick={() => m.fees.splice(i, 1)} aria-label="Remover faixa"><Icon name="x" /></button>
						</div>
					{/each}
					<button type="button" class="btn" style="justify-self:start" onclick={() => m.fees.push({ n: (m.fees.at(-1)?.n ?? 0) + 1, pct: '' })}><Icon name="plus" />Faixa</button>
					{#if form.errors.fees}<span class="err" role="alert">{form.errors.fees}</span>{/if}
				</div>
				<label class="sw-row"><span>Baixa automática no vencimento<small class="help" style="display:block">Desligue para conferir cada recebimento com o extrato</small></span><input type="checkbox" class="sw" bind:checked={m.auto_settle} /></label>
			{/if}
			<Field label="Conta de destino" id="mt-a">
				<select id="mt-a" class="inp" bind:value={m.account_id}>
					<option value="">Nenhuma</option>
					{#each accounts.filter((a) => a.active) as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
				</select>
			</Field>
			<label class="sw-row"><span>Ativa</span><input type="checkbox" class="sw" bind:checked={m.active} /></label>
			<div><button class="btn pri" disabled={form.busy}>Salvar</button></div>
		</form>
	{/if}
</Inspector>

<Inspector open={insp === 'category'} title={cd.c?.name ?? ''} subtitle="Resultado e contador" onclose={() => (insp = null)}>
	{#if insp === 'category' && cd.c}
		{@const c = cd.c}
		<form class="stack" onsubmit={(e) => { e.preventDefault(); savePlan(); }}>
			<Field label="Linha no resultado (DRE)" id="cp-g" error={form.errors.dre_group} help="Define onde o valor aparece no Resultado do Financeiro. Gorjetas, vales e transferências ficam fora.">
				<select id="cp-g" class="inp" bind:value={cd.dre_group}>{#each GROUPS[c.direction] ?? [] as [k, l] (k)}<option value={k}>{l}</option>{/each}</select>
			</Field>
			{#if cd.dre_group === 'expense'}
				<label class="sw-row"><span>Despesa fixa<small class="help" style="display:block">Aluguel, salários, sistemas: entram no ponto de equilíbrio. As variáveis acompanham o movimento.</small></span><input type="checkbox" class="sw" bind:checked={cd.fixed} /></label>
			{/if}
			<Field label="Código no plano de contas" id="cp-l" error={form.errors.ledger_code} help="Opcional. Peça ao seu contador; vai na exportação."><input id="cp-l" class="inp" bind:value={cd.ledger_code} placeholder="Ex.: 3.1.01" /></Field>
			<div class="row-flex"><button class="btn pri" disabled={form.busy}>Salvar</button></div>
		</form>
	{/if}
</Inspector>
