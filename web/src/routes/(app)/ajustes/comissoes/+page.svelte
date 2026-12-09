<script lang="ts">
	// Regras de comissão (CO-02): padrão do salão e exceções por profissional.
	import { page } from '$app/state';
	import { ApiError, get, put } from '#lib/api/client.ts';
	import type { CommissionOverrides, CommissionRules, Professional } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';

	const canEdit = $derived(session.can('settings', 'edit'));
	let rules = $state<CommissionRules | null>(null);
	let failed = $state(false);
	let busy = $state(false);
	let pros = $state<Professional[]>([]);
	let pro = $state(page.url.searchParams.get('profissional') ?? '');
	let ov = $state<CommissionOverrides>({});

	// Percentuais editados como texto ("10" ou "12,5").
	let adminPct = $state('0');
	let asstPct = $state('10');
	const toBp = (s: string) => Math.round(Number(String(s).replace(',', '.')) * 100);
	const toPct = (bp: number) => String(bp / 100).replace('.', ',');

	$effect(() => {
		get<{ rules: CommissionRules }>('/commissions/settings')
			.then((r) => {
				rules = r.rules;
				adminPct = toPct(r.rules.admin_fee_bp);
				asstPct = toPct(r.rules.assistant_bp);
			})
			.catch(() => (failed = true));
		get<Professional[]>('/team/professionals').then((p) => (pros = p.filter((x) => x.active && x.receives_commission))).catch(() => {});
	});
	let ovAdmin = $state('');
	let ovAsst = $state('');
	$effect(() => {
		if (!pro) return;
		get<{ overrides: CommissionOverrides }>(`/commissions/professionals/${pro}/rules`)
			.then((r) => {
				ov = r.overrides;
				ovAdmin = r.overrides.admin_fee_bp == null ? '' : toPct(r.overrides.admin_fee_bp);
				ovAsst = r.overrides.assistant_bp == null ? '' : toPct(r.overrides.assistant_bp);
			})
			.catch((x) => toasts.error(x));
	});

	async function save() {
		if (!rules) return;
		busy = true;
		try {
			const body = { ...rules, admin_fee_bp: toBp(adminPct), assistant_bp: toBp(asstPct) };
			if (Number.isNaN(body.admin_fee_bp) || Number.isNaN(body.assistant_bp)) throw new Error('Percentual inválido.');
			rules = (await put<{ rules: CommissionRules }>('/commissions/settings', { rules: body })).rules;
			toasts.show('Regras do salão salvas. Valem para as próximas comandas.');
		} catch (x) {
			toasts.error(x instanceof ApiError || x instanceof Error ? x.message : x);
		} finally {
			busy = false;
		}
	}
	async function savePro() {
		busy = true;
		try {
			const body: CommissionOverrides = {
				...ov,
				admin_fee_bp: ovAdmin.trim() === '' ? null : toBp(ovAdmin),
				assistant_bp: ovAsst.trim() === '' ? null : toBp(ovAsst)
			};
			await put(`/commissions/professionals/${pro}/rules`, { overrides: body });
			toasts.show(`Regras de ${pros.find((p) => p.id === pro)?.display_name ?? 'profissional'} salvas`);
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		} finally {
			busy = false;
		}
	}

	type BoolKey = 'deduct_card_fees' | 'discount_reduces_base' | 'deduct_additional_cost' | 'deduct_products' | 'courtesy_pays' | 'assistant_from_professional';
	const BOOLS: [BoolKey, string, string][] = [
		['discount_reduces_base', 'Descontos reduzem a base', 'Desconto no item e desconto geral da comanda saem antes de calcular'],
		['deduct_card_fees', 'Descontar a taxa do cartão', 'A parte da taxa da maquininha que cabe a cada item sai da base'],
		['deduct_additional_cost', 'Descontar o custo adicional', 'Mesmo nos serviços que não pedem isso no cadastro'],
		['deduct_products', 'Descontar os produtos consumidos', 'Custo dos produtos usados no serviço, mesmo que o serviço não peça'],
		['courtesy_pays', 'Cortesia e permuta pagam comissão', 'Sobre o preço de tabela do serviço'],
		['assistant_from_professional', 'Auxiliar sai da comissão da profissional', 'Desligado: o salão paga o auxiliar à parte']
	];
	function tri(k: BoolKey): string {
		const v = ov[k];
		return v == null ? '' : v ? 'yes' : 'no';
	}
	function setTri(k: BoolKey, v: string) {
		ov = { ...ov, [k]: v === '' ? null : v === 'yes' };
	}
</script>

<Page title="Regras de comissão" subtitle="Como a comissão é calculada em cada comanda">
	{#if failed}
		<Empty text="Não foi possível carregar as regras."><a class="btn" href="/ajustes"><Icon name="l" />Voltar</a></Empty>
	{:else if !rules}
		<div class="skeleton" style="height:320px"></div>
	{:else}
		<div class="stack" style="max-width:720px">
			<div>
				<div class="lh">Padrão do salão</div>
				<div class="list card" style="padding:4px 16px">
					<div class="sw-row">
						<label for="basis">Mês da comissão pela data<small class="help" style="display:block">Recebimento: no cartão parcelado, conta quando cai a última parcela</small></label>
						<select id="basis" class="inp" style="width:auto" bind:value={rules.basis} disabled={!canEdit}>
							<option value="billing">do faturamento</option>
							<option value="receipt">do recebimento</option>
						</select>
					</div>
					{#each BOOLS as [k, label, help] (k)}
						<label class="sw-row"><span>{label}<small class="help" style="display:block">{help}</small></span><input type="checkbox" class="sw" bind:checked={rules[k]} disabled={!canEdit} /></label>
					{/each}
					<div class="sw-row">
						<label for="adm">Taxa administrativa (%)<small class="help" style="display:block">Sai da base depois das outras deduções</small></label>
						<input id="adm" class="inp" inputmode="decimal" style="width:90px;text-align:right" bind:value={adminPct} disabled={!canEdit} />
					</div>
					<div class="sw-row">
						<label for="ast">Comissão do auxiliar (%)<small class="help" style="display:block">Sobre o valor líquido do item</small></label>
						<input id="ast" class="inp" inputmode="decimal" style="width:90px;text-align:right" bind:value={asstPct} disabled={!canEdit} />
					</div>
				</div>
				<p class="help">O percentual de cada serviço e produto fica no catálogo. Mudanças valem para as comandas faturadas daqui em diante; o que já foi faturado mantém a conta da época.</p>
				{#if canEdit}<button class="btn pri" disabled={busy} onclick={save}>Salvar regras do salão</button>{/if}
			</div>

			<div>
				<div class="lh">Exceções por profissional</div>
				{#if !pros.length}
					<p class="sec">Nenhuma profissional recebe comissão.</p>
				{:else}
					<select class="inp" bind:value={pro} aria-label="Profissional" style="max-width:320px;margin-bottom:8px">
						<option value="">Escolha a profissional</option>
						{#each pros as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
					</select>
					{#if pro}
						<div class="list card" style="padding:4px 16px">
							<div class="sw-row">
								<label for="o-basis">Mês da comissão pela data</label>
								<select id="o-basis" class="inp" style="width:auto" value={ov.basis ?? ''} onchange={(e) => (ov = { ...ov, basis: (e.currentTarget.value || null) as CommissionRules['basis'] | null })} disabled={!canEdit}>
									<option value="">Como o salão</option><option value="billing">do faturamento</option><option value="receipt">do recebimento</option>
								</select>
							</div>
							{#each BOOLS as [k, label] (k)}
								<div class="sw-row">
									<label for="o-{k}">{label}</label>
									<select id="o-{k}" class="inp" style="width:auto" value={tri(k)} onchange={(e) => setTri(k, e.currentTarget.value)} disabled={!canEdit}>
										<option value="">Como o salão ({rules[k] ? 'sim' : 'não'})</option><option value="yes">Sim</option><option value="no">Não</option>
									</select>
								</div>
							{/each}
							<div class="sw-row">
								<label for="o-adm">Taxa administrativa (%)</label>
								<input id="o-adm" class="inp" inputmode="decimal" style="width:120px;text-align:right" placeholder="Salão: {adminPct}" bind:value={ovAdmin} disabled={!canEdit} />
							</div>
							<div class="sw-row">
								<label for="o-ast">Comissão do auxiliar (%)</label>
								<input id="o-ast" class="inp" inputmode="decimal" style="width:120px;text-align:right" placeholder="Salão: {asstPct}" bind:value={ovAsst} disabled={!canEdit} />
							</div>
						</div>
						<p class="help">Em branco ou “Como o salão” segue o padrão acima. O percentual por serviço desta profissional fica no catálogo, em Personalizar por profissional.</p>
						{#if canEdit}<button class="btn pri" disabled={busy} onclick={savePro}>Salvar exceções</button>{/if}
					{/if}
				{/if}
			</div>
		</div>
	{/if}
</Page>
