<script lang="ts">
	// Fidelidade por pontos e níveis e indicação premiada (MK-11): regras,
	// níveis, prêmios e indicações recentes.
	import { ApiError, get, post, put } from '#lib/api/client.ts';
	import type { LoyaltyProgram, LoyaltyReward, LoyaltySettings } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateBR, moneyInput, parseMoney } from '#lib/format.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';

	let data = $state<LoyaltyProgram | null>(null);
	let failed = $state(false);
	let f = $state<LoyaltySettings | null>(null);
	async function load() {
		try {
			data = await get<LoyaltyProgram>('/loyalty');
			f = structuredClone($state.snapshot(data.settings));
			failed = false;
		} catch {
			failed = true;
		}
	}
	load();

	let errs = $state<Record<string, string>>({});
	let busy = $state(false);
	const dirty = $derived(!!data && !!f && JSON.stringify(f) !== JSON.stringify(data.settings));
	async function save() {
		if (!f) return;
		busy = true;
		errs = {};
		try {
			const s = await put<LoyaltySettings>('/loyalty/settings', {
				...f,
				points_per_real: Number(f.points_per_real), validity_days: Number(f.validity_days),
				referrer_points: Number(f.referrer_points), referred_points: Number(f.referred_points),
				tiers: f.tiers.map((t) => ({ name: t.name, min_points: Number(t.min_points), bonus_bp: Math.round(Number(t.bonus_bp)) }))
			});
			toasts.show(s.enabled ? 'Programa de fidelidade salvo' : 'Programa de fidelidade desligado');
			await load();
		} catch (x) {
			if (x instanceof ApiError && x.field) errs = { [x.field]: x.message };
			else toasts.error(x);
		} finally {
			busy = false;
		}
	}
	function addTier() {
		if (!f || f.tiers.length >= 5) return;
		const last = f.tiers[f.tiers.length - 1];
		f.tiers.push({ name: '', min_points: (last?.min_points ?? 0) + 1000, bonus_bp: (last?.bonus_bp ?? 0) + 1000 });
	}

	// ---- prêmios ----
	let open = $state(false);
	let rf = $state({ id: '', name: '', points: 500, credit: '', active: true, version: 0 });
	let rerr = $state<Record<string, string>>({});
	function openReward(r?: LoyaltyReward) {
		rf = r ? { id: r.id, name: r.name, points: r.points, credit: r.credit_cents ? moneyInput(r.credit_cents) : '', active: r.active, version: r.version } : { id: '', name: '', points: 500, credit: '', active: true, version: 0 };
		rerr = {};
		open = true;
	}
	async function saveReward(e: SubmitEvent) {
		e.preventDefault();
		rerr = {};
		const body = { name: rf.name, points: Number(rf.points), credit_cents: parseMoney(rf.credit) ?? 0, active: rf.active, version: rf.version || null };
		try {
			if (rf.id) await put(`/loyalty/rewards/${rf.id}`, body);
			else await post('/loyalty/rewards', body);
			toasts.show(rf.id ? 'Prêmio salvo' : 'Prêmio criado');
			open = false;
			load();
		} catch (x) {
			if (x instanceof ApiError && x.field) rerr = { [x.field]: x.message };
			else rerr = { form: x instanceof ApiError ? x.message : 'Não foi possível salvar.' };
		}
	}
	const value = (pts: number) => (f && f.points_per_real ? brl(Math.round((pts * 100) / f.points_per_real)) : '');
	const STL = { pending: ['Aguardando 1ª visita', 'var(--st-agu)'], rewarded: ['Premiada', 'var(--st-conf)'], cancelled: ['Cancelada', 'var(--st-canc)'] } as const;
</script>

{#if failed}
	<Empty text="Não foi possível carregar a fidelidade."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !data || !f}
	<div class="skeleton" style="height:320px"></div>
{:else}
	{@const o = data.overview}
	<div class="kpis" style="grid-template-columns:repeat(auto-fit,minmax(150px,1fr))">
		<div class="kpi"><span class="cap">Clientes com pontos</span><span class="v">{o.members}</span><small>Já ganharam ao menos uma vez</small></div>
		<div class="kpi"><span class="cap">Pontos dados em 30 dias</span><span class="v">{o.earned_30d.toLocaleString('pt-BR')}</span><small>Comandas e indicações</small></div>
		<div class="kpi"><span class="cap">Trocados em 30 dias</span><span class="v">{o.redeemed_30d.toLocaleString('pt-BR')}</span><small>Em prêmios</small></div>
		<div class="kpi"><span class="cap">Indicações</span><span class="v">{o.referrals_rewarded}</span><small>{o.referrals_pending} aguardando a 1ª visita</small></div>
	</div>

	<div class="ly-grid">
		<section class="card ly-box">
			<label class="sw-row"><span><b>Programa de pontos</b><span class="sec ly-sub">A cliente junta pontos a cada comanda e troca por prêmios.</span></span>
				<input type="checkbox" class="sw" bind:checked={f.enabled} disabled={!data.can_edit} /></label>
			<div class="ly-fields" class:off={!f.enabled}>
				<Field label="Pontos por R$ 1,00" id="ly-ppr" error={errs.points_per_real} help="Sobre o que a cliente pagou (sem a parte em cashback).">
					<input id="ly-ppr" class="inp" type="number" min="1" max="100" bind:value={f.points_per_real} disabled={!data.can_edit} />
				</Field>
				<Field label="Validade dos pontos" id="ly-val" error={errs.validity_days} help="Os mais antigos são usados primeiro.">
					<div class="ly-suf"><input id="ly-val" class="inp" type="number" min="30" max="1095" bind:value={f.validity_days} disabled={!data.can_edit} /><span>dias</span></div>
				</Field>
			</div>

			<div class:off={!f.enabled}>
				<div class="ly-h"><b>Níveis</b><span class="sec">Pelos pontos ganhos nos últimos 12 meses. Trocar pontos não derruba o nível.</span></div>
				<table class="tbl ly-tiers">
					<thead><tr><th>Nível</th><th class="num">A partir de</th><th class="num">Bônus</th>{#if data.can_edit}<th style="width:36px"></th>{/if}</tr></thead>
					<tbody>
						{#each f.tiers as t, i (i)}
							<tr>
								<td><input class="inp" aria-label="Nome do nível {i + 1}" bind:value={t.name} maxlength="20" disabled={!data.can_edit} /></td>
								<td class="num"><input class="inp ly-n" type="number" min="0" aria-label="Pontos para o nível {i + 1}" bind:value={t.min_points} disabled={!data.can_edit || i === 0} /></td>
								<td class="num"><div class="ly-suf"><input class="inp ly-n" type="number" min="0" max="100" aria-label="Bônus do nível {i + 1}" value={t.bonus_bp / 100} disabled={!data.can_edit} oninput={(e) => (t.bonus_bp = Math.round(Number(e.currentTarget.value) * 100))} /><span>%</span></div></td>
								{#if data.can_edit}<td>{#if i > 0}<button class="btn icon ghost" aria-label="Tirar o nível {t.name}" onclick={() => f!.tiers.splice(i, 1)}><Icon name="trash" /></button>{/if}</td>{/if}
							</tr>
						{/each}
					</tbody>
				</table>
				{#if errs.tiers}<span class="err" role="alert">{errs.tiers}</span>{/if}
				{#if data.can_edit && f.tiers.length < 5}<button class="btn ghost" onclick={addTier}><Icon name="plus" />Adicionar nível</button>{/if}
			</div>

			<label class="sw-row" class:off={!f.enabled}><span><b>Indicação premiada</b><span class="sec ly-sub">Cada cliente tem um link. Quem chega por ele e fecha a primeira comanda ganha, e quem indicou também.</span></span>
				<input type="checkbox" class="sw" bind:checked={f.referral_enabled} disabled={!data.can_edit} /></label>
			<div class="ly-fields" class:off={!f.enabled || !f.referral_enabled}>
				<Field label="Pontos para quem indicou" id="ly-rp" error={errs.referrer_points}><input id="ly-rp" class="inp" type="number" min="0" bind:value={f.referrer_points} disabled={!data.can_edit} /></Field>
				<Field label="Pontos para a indicada" id="ly-dp" error={errs.referred_points}><input id="ly-dp" class="inp" type="number" min="0" bind:value={f.referred_points} disabled={!data.can_edit} /></Field>
			</div>
			<ul class="sec ly-list">
				<li>Também vale a indicação marcada no cadastro (campo "Indicada por"), na primeira comanda.</li>
				<li>Reabrir a comanda estorna os pontos dela e a indicação volta a aguardar.</li>
				<li>Quem indicou recebe um WhatsApp quando ganha os pontos.</li>
			</ul>
			{#if data.can_edit}
				<div style="display:flex;gap:8px;justify-content:flex-end">
					{#if dirty}<button class="btn" onclick={() => { f = structuredClone($state.snapshot(data!.settings)); errs = {}; }}>Desfazer</button>{/if}
					<button class="btn pri" disabled={busy || !dirty} onclick={save}>Salvar regras</button>
				</div>
			{:else}
				<p class="sec">Só quem edita o Marketing muda as regras.</p>
			{/if}
		</section>

		<div class="ly-col">
			<section class="card ly-box">
				<div class="ly-bar"><b>Prêmios</b>{#if data.can_edit}<button class="btn" onclick={() => openReward()}><Icon name="plus" />Novo prêmio</button>{/if}</div>
				{#if !data.rewards.length}
					<Empty text="Nenhum prêmio ainda. Crie prêmios como crédito para a próxima visita ou um brinde entregue no salão." />
				{:else}
					<table class="tbl">
						<thead><tr><th>Prêmio</th><th class="num">Pontos</th><th class="num opt">Trocas</th></tr></thead>
						<tbody>
							{#each data.rewards as r (r.id)}
								<tr class:dim={!r.active} onclick={() => data!.can_edit && openReward(r)}>
									<td>{r.name}<div class="sec" style="font-size:12px">{r.credit_cents ? `Vira ${brl(r.credit_cents)} de crédito` : 'Brinde entregue no salão'}{r.active ? '' : ' · desativado'}</div></td>
									<td class="num">{r.points.toLocaleString('pt-BR')}<div class="sec" style="font-size:12px">≈ {value(r.points)} gastos</div></td>
									<td class="num opt">{r.redeemed}</td>
								</tr>
							{/each}
						</tbody>
					</table>
				{/if}
			</section>
			<section class="card ly-box">
				<b>Indicações recentes</b>
				{#if !data.referrals.length}
					<Empty text="Nenhuma indicação ainda. O link de cada cliente fica na ficha dela, na aba Fidelidade." />
				{:else}
					<ul class="ly-refs">
						{#each data.referrals as r (r.id)}
							<li>
								<span class="grow"><a href="/clientes/{r.referrer_id}">{r.referrer_name}</a> indicou <a href="/clientes/{r.referred_id}">{r.referred_name}</a><small class="sec">{dateBR(r.created_at)} · {r.origin === 'link' ? 'pelo link' : 'no cadastro'}</small></span>
								<span class="tag"><i style="background:{STL[r.status][1]}"></i>{STL[r.status][0]}</span>
							</li>
						{/each}
					</ul>
				{/if}
			</section>
		</div>
	</div>
{/if}

<Inspector bind:open title={rf.id ? 'Editar prêmio' : 'Novo prêmio'} subtitle="Troca feita na ficha da cliente">
	<form id="ly-rf" class="stack" onsubmit={saveReward}>
		<Field label="Nome" id="ly-rn" error={rerr.name}><input id="ly-rn" class="inp" bind:value={rf.name} maxlength="80" placeholder="Ex.: Hidratação grátis" /></Field>
		<div class="grid2">
			<Field label="Pontos" id="ly-rpt" error={rerr.points}><input id="ly-rpt" class="inp" type="number" min="1" bind:value={rf.points} /></Field>
			<Field label="Vira crédito de" id="ly-rc" error={rerr.credit_cents} help="Vazio = brinde entregue no salão."><div class="ly-suf"><span>R$</span><input id="ly-rc" class="inp" inputmode="decimal" placeholder="0,00" bind:value={rf.credit} /></div></Field>
		</div>
		{#if rf.points > 0}<p class="sec" style="margin:0">A cliente junta {Number(rf.points).toLocaleString('pt-BR')} pontos gastando cerca de {value(Number(rf.points))}.</p>{/if}
		{#if rf.id}<label class="sw-row"><span>Disponível para troca</span><input type="checkbox" class="sw" bind:checked={rf.active} /></label>{/if}
		{#if rerr.form}<div class="banner err" role="alert">{rerr.form}</div>{/if}
	</form>
	{#snippet footer()}
		<button class="btn" onclick={() => (open = false)}>Cancelar</button>
		<button class="btn pri" type="submit" form="ly-rf">Salvar prêmio</button>
	{/snippet}
</Inspector>

<style>
	.ly-grid { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 16px; align-items: start; }
	@media (max-width: 1000px) { .ly-grid { grid-template-columns: 1fr; } }
	.ly-col { display: grid; gap: 16px; }
	.ly-box { padding: 16px; display: grid; gap: 12px; }
	.ly-sub { display: block; font-size: 13px; font-weight: 400; margin-top: 2px; }
	.ly-fields { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; align-items: start; }
	@media (max-width: 560px) { .ly-fields { grid-template-columns: 1fr; } }
	.off { opacity: 0.55; }
	.ly-suf { display: flex; align-items: center; gap: 6px; }
	.ly-suf .inp { flex: 1; min-width: 0; margin: 0; }
	.ly-suf span { color: var(--text2); font-size: 13px; }
	.ly-h { display: grid; gap: 2px; margin-bottom: 6px; }
	.ly-h .sec { font-size: 13px; }
	.ly-tiers td { vertical-align: middle; }
	.ly-n { width: 84px; text-align: right; }
	.ly-list { margin: 0; padding-left: 18px; font-size: 13px; line-height: 1.5; }
	.ly-bar { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
	.ly-refs { list-style: none; margin: 0; padding: 0; display: grid; }
	.ly-refs li { display: flex; align-items: center; gap: 10px; padding: 10px 0; border-top: 1px solid var(--sep); }
	.ly-refs li:first-child { border-top: 0; }
	.ly-refs small { display: block; }
	.ly-refs .grow { flex: 1; min-width: 0; }
	tr.dim td { opacity: 0.55; }
</style>
