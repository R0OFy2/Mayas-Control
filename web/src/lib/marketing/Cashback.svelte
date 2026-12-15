<script lang="ts">
	// Cashback por item (MK-10): regras do programa, percentual de cada
	// serviço e produto e números do mês.
	import { ApiError, get, put } from '#lib/api/client.ts';
	import type { CashbackItem, CashbackSettings, CashbackView } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, moneyInput, parseMoney } from '#lib/format.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Seg from '#lib/ui/Seg.svelte';

	let data = $state<CashbackView | null>(null);
	let failed = $state(false);
	let f = $state<CashbackSettings | null>(null);
	let minTxt = $state('');
	async function load() {
		try {
			data = await get<CashbackView>('/cashback');
			f = { ...data.settings };
			minTxt = data.settings.min_order_cents ? moneyInput(data.settings.min_order_cents) : '';
			failed = false;
		} catch {
			failed = true;
		}
	}
	load();

	const pctTxt = (bp: number) => (bp / 100).toLocaleString('pt-BR', { maximumFractionDigits: 2 });
	const parsePct = (s: string): number | null => {
		const t = s.replace('%', '').replace(',', '.').trim();
		if (!t) return null;
		const n = Number(t);
		return Number.isFinite(n) ? Math.round(n * 100) : NaN;
	};

	let errs = $state<Record<string, string>>({});
	let busy = $state(false);
	const dirty = $derived(
		!!data && !!f && (JSON.stringify({ ...f, min_order_cents: parseMoney(minTxt) ?? 0 }) !== JSON.stringify(data.settings))
	);
	async function save() {
		if (!f) return;
		busy = true;
		errs = {};
		try {
			data = await put<CashbackView>('/cashback', { ...f, min_order_cents: parseMoney(minTxt) ?? 0 });
			f = { ...data.settings };
			toasts.show(f.enabled ? 'Cashback salvo' : 'Cashback desligado');
		} catch (x) {
			if (x instanceof ApiError && x.field) errs = { [x.field]: x.message };
			else toasts.error(x);
		} finally {
			busy = false;
		}
	}

	let kind = $state<'service' | 'product'>('service');
	let q = $state('');
	const shown = $derived(
		(data?.items ?? []).filter((i) => i.kind === kind && (!q.trim() || i.name.toLowerCase().includes(q.trim().toLowerCase())))
	);
	let rowErr = $state<Record<string, string>>({});
	async function setRate(it: CashbackItem, raw: string) {
		const bp = parsePct(raw);
		if (bp !== null && (Number.isNaN(bp) || bp < 0 || bp > 5000)) {
			rowErr = { ...rowErr, [it.id]: 'De 0% a 50%' };
			return;
		}
		if (bp === it.cashback_bp) return;
		const { [it.id]: _, ...rest } = rowErr;
		rowErr = rest;
		try {
			const r = await put<CashbackItem>(`/cashback/items/${it.kind}/${it.id}`, { cashback_bp: bp });
			it.cashback_bp = r.cashback_bp;
			toasts.show(`${it.name}: ${bp === null ? 'usa o padrão' : `${pctTxt(bp)}%`}`);
		} catch (x) {
			toasts.error(x);
		}
	}
	const rateOf = (it: CashbackItem) => it.cashback_bp ?? f?.default_bp ?? 0;
</script>

{#if failed}
	<Empty text="Não foi possível carregar o cashback."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !data || !f}
	<div class="skeleton" style="height:320px"></div>
{:else}
	{@const s = data.summary}
	<div class="cb-mets">
		<div class="card met"><span class="cap">Saldo das clientes</span><b>{brl(s.outstanding_cents)}</b><span class="d">{s.clients_with_balance} {s.clients_with_balance === 1 ? 'cliente' : 'clientes'} com saldo</span></div>
		<div class="card met"><span class="cap">Vence em 30 dias</span><b>{brl(s.expiring_30d_cents)}</b><span class="d">Bom motivo para chamar de volta</span></div>
		<div class="card met"><span class="cap">Gerado no mês</span><b>{brl(s.earned_month_cents)}</b><span class="d">Em comandas faturadas</span></div>
		<div class="card met"><span class="cap">Usado no mês</span><b>{brl(s.used_month_cents)}</b><span class="d">Como pagamento</span></div>
	</div>

	<div class="cb-grid">
		<section class="card cb-rules">
			<label class="sw-row"><span><b>Programa de cashback</b><span class="sec cb-sub">A cliente ganha uma parte do que pagou para usar na próxima visita.</span></span>
				<input type="checkbox" class="sw" bind:checked={f.enabled} disabled={!data.can_edit} /></label>
			<div class="cb-fields" class:off={!f.enabled}>
				<Field label="Percentual padrão" id="cb-def" error={errs.default_bp} help="Vale para os itens sem percentual próprio. Até 50%.">
					<div class="cb-suf"><input id="cb-def" class="inp" inputmode="decimal" value={pctTxt(f.default_bp)} disabled={!data.can_edit}
						onchange={(e) => { const v = parsePct(e.currentTarget.value); if (v !== null && !Number.isNaN(v)) f!.default_bp = v; }} /><span>%</span></div>
				</Field>
				<Field label="Validade" id="cb-val" error={errs.validity_days} help="Cada crédito vence nesse prazo, contado do faturamento.">
					<div class="cb-suf"><input id="cb-val" class="inp" type="number" min="7" max="730" bind:value={f.validity_days} disabled={!data.can_edit} /><span>dias</span></div>
				</Field>
				<Field label="Uso máximo por compra" id="cb-max" error={errs.max_use_bp} help="Parte do total da comanda que pode ser paga com cashback.">
					<div class="cb-suf"><input id="cb-max" class="inp" inputmode="decimal" value={pctTxt(f.max_use_bp)} disabled={!data.can_edit}
						onchange={(e) => { const v = parsePct(e.currentTarget.value); if (v !== null && !Number.isNaN(v)) f!.max_use_bp = v; }} /><span>%</span></div>
				</Field>
				<Field label="Compra mínima para usar" id="cb-min" error={errs.min_order_cents} help="Deixe vazio para qualquer valor.">
					<div class="cb-suf"><span>R$</span><input id="cb-min" class="inp" inputmode="decimal" placeholder="0,00" bind:value={minTxt} disabled={!data.can_edit} /></div>
				</Field>
			</div>
			<ul class="sec cb-rules-list">
				<li>Gera em serviços e produtos de comandas com cliente. Cortesias, pacotes e gorjetas não geram.</li>
				<li>A parte paga com cashback não gera cashback de novo.</li>
				<li>Reabrir a comanda tira o cashback que ela gerou e devolve o que foi usado.</li>
			</ul>
			{#if data.can_edit}
				<div style="display:flex;gap:8px;justify-content:flex-end">
					{#if dirty}<button class="btn" onclick={() => { f = { ...data!.settings }; minTxt = data!.settings.min_order_cents ? moneyInput(data!.settings.min_order_cents) : ''; errs = {}; }}>Desfazer</button>{/if}
					<button class="btn pri" disabled={busy || !dirty} onclick={save}>Salvar regras</button>
				</div>
			{:else}
				<p class="sec">Só quem edita o Marketing muda as regras.</p>
			{/if}
		</section>

		<section class="card cb-items">
			<div class="cb-bar">
				<Seg label="Tipo" bind:value={kind} options={[['service', 'Serviços'], ['product', 'Produtos']]} />
				<input class="inp" type="search" placeholder="Buscar" aria-label="Buscar item" bind:value={q} style="max-width:200px" />
			</div>
			<p class="sec" style="margin:0 0 8px;font-size:13px">Deixe vazio para usar o padrão ({pctTxt(f.default_bp)}%). Use 0 para o item não gerar cashback.</p>
			{#if !shown.length}
				<Empty text={q ? 'Nenhum item encontrado.' : kind === 'service' ? 'Nenhum serviço ativo no catálogo.' : 'Nenhum produto de venda no catálogo.'} />
			{:else}
				<table class="tbl">
					<thead><tr><th>Item</th><th class="num opt">Preço</th><th class="num">Cashback</th><th class="num opt">Devolve</th></tr></thead>
					<tbody>
						{#each shown as it (it.id)}
							<tr>
								<td>{it.name}{#if it.category}<div class="sec" style="font-size:12px">{it.category}</div>{/if}</td>
								<td class="num opt">{brl(it.price_cents)}</td>
								<td class="num">
									<div class="cb-suf cb-rate">
										<input class="inp" inputmode="decimal" aria-label="Cashback de {it.name}" placeholder={pctTxt(f.default_bp)}
											value={it.cashback_bp === null ? '' : pctTxt(it.cashback_bp)} disabled={!data.can_edit}
											onchange={(e) => setRate(it, e.currentTarget.value)} /><span>%</span>
									</div>
									{#if rowErr[it.id]}<div class="err" role="alert" style="font-size:12px">{rowErr[it.id]}</div>{/if}
								</td>
								<td class="num opt sec">{brl(Math.round((it.price_cents * rateOf(it)) / 10000))}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			{/if}
		</section>
	</div>
{/if}

<style>
	.cb-mets { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 12px; margin-bottom: 16px; }
	@media (max-width: 900px) { .cb-mets { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
	.cb-grid { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1.3fr); gap: 16px; align-items: start; }
	@media (max-width: 1000px) { .cb-grid { grid-template-columns: 1fr; } }
	.cb-rules, .cb-items { padding: 16px; display: grid; gap: 12px; }
	.cb-sub { display: block; font-size: 13px; font-weight: 400; margin-top: 2px; }
	.cb-fields { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; align-items: start; }
	.cb-fields.off { opacity: 0.55; }
	@media (max-width: 560px) { .cb-fields { grid-template-columns: 1fr; } }
	.cb-suf { display: flex; align-items: center; gap: 6px; }
	.cb-suf .inp { flex: 1; min-width: 0; margin: 0; }
	.cb-suf span { color: var(--text2); font-size: 13px; }
	.cb-rate { justify-content: flex-end; }
	.cb-rate .inp { width: 72px; text-align: right; }
	.cb-rules-list { margin: 0; padding-left: 18px; font-size: 13px; line-height: 1.5; }
	.cb-bar { display: flex; gap: 8px; align-items: center; justify-content: space-between; flex-wrap: wrap; }
</style>
