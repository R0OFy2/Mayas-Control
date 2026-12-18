<script lang="ts">
	// Fidelidade da cliente (MK-11): saldo, nível, extrato, troca de prêmios
	// e link de indicação.
	import { ApiError, get, post } from '#lib/api/client.ts';
	import type { ClientLoyalty, LoyaltyReward, PointRow } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, dateBR, dateTimeBR, pct } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';

	let { clientId, name, phone, onchange }: { clientId: string; name: string; phone: string | null; onchange?: () => void } = $props();
	let d = $state<ClientLoyalty | null>(null);
	let failed = $state(false);
	async function load() {
		try {
			d = await get<ClientLoyalty>(`/clients/${clientId}/loyalty`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void clientId;
		load();
	});
	const first = $derived(name.split(' ')[0] ?? name);
	const KL: Record<PointRow['kind'], string> = { earn: 'Comanda', redeem: 'Troca', referral: 'Indicação', adjust: 'Ajuste', reversal: 'Estorno' };
	const progress = $derived(d && d.next_missing !== null ? Math.min(100, Math.round((d.earned_12m / (d.earned_12m + d.next_missing)) * 100)) : 100);

	let busy = $state('');
	async function redeem(r: LoyaltyReward) {
		if (!d) return;
		const ok = await dialog.confirm(`Trocar ${r.points.toLocaleString('pt-BR')} pontos por ${r.name}?`, r.credit_cents ? `${brl(r.credit_cents)} entram como crédito de ${first} para usar na comanda.` : `Entregue o brinde para ${first} no salão.`, 'Trocar pontos', false);
		if (!ok) return;
		busy = r.id;
		try {
			d = await post<ClientLoyalty>(`/clients/${clientId}/loyalty/redeem`, { reward_id: r.id });
			toasts.show(`${r.name}: troca feita, saldo de ${d.balance.toLocaleString('pt-BR')} pontos`);
			if (r.credit_cents) onchange?.();
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
		} finally {
			busy = '';
		}
	}
	async function copy() {
		if (!d?.referral_url) return;
		try {
			await navigator.clipboard.writeText(d.referral_url);
			toasts.show('Link de indicação copiado');
		} catch {
			toasts.error('Não foi possível copiar. Selecione o link e copie.');
		}
	}
	const waShare = $derived(
		d?.referral_url && phone
			? `https://wa.me/${phone.replace('+', '')}?text=${encodeURIComponent(`Oi, ${first}! Indique o salão para as suas amigas com este link: ${d.referral_url} — quem vier por ele ganha ${d.referred_points} pontos na primeira visita e você ganha ${d.referrer_points}.`)}`
			: ''
	);

	// ---- ajuste ----
	let open = $state(false);
	let af = $state({ dir: 'in' as 'in' | 'out', points: '', reason: '' });
	let aerr = $state<Record<string, string>>({});
	async function adjust(e: SubmitEvent) {
		e.preventDefault();
		aerr = {};
		const n = Math.round(Number(af.points));
		try {
			d = await post<ClientLoyalty>(`/clients/${clientId}/loyalty/adjust`, { points: af.dir === 'in' ? n : -n, reason: af.reason });
			toasts.show('Pontos ajustados');
			open = false;
		} catch (x) {
			if (x instanceof ApiError && x.field) aerr = { [x.field]: x.message };
			else aerr = { form: x instanceof ApiError ? x.message : 'Não foi possível ajustar.' };
		}
	}
</script>

{#if failed}
	<Empty text="Não foi possível carregar a fidelidade."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !d}
	<div class="skeleton" style="height:200px"></div>
{:else if !d.enabled && !d.history.length}
	<Empty text="O programa de fidelidade está desligado. Ligue em Marketing > Fidelidade para a cliente juntar pontos a cada comanda.">
		<a class="btn" href="/marketing?visao=fidelidade"><Icon name="gift" />Configurar fidelidade</a>
	</Empty>
{:else}
	<div class="lt-top">
		<div class="card lt-bal">
			<span class="cap">Saldo de pontos</span>
			<b class="lt-n">{d.balance.toLocaleString('pt-BR')}</b>
			{#if d.expiring > 0 && d.expiring_on}<small class="lt-warn"><Icon name="clock" />{d.expiring.toLocaleString('pt-BR')} vencem em {dateBR(d.expiring_on)}</small>{:else}<small class="sec">Nenhum ponto vencendo nos próximos 30 dias</small>{/if}
		</div>
		<div class="card lt-bal">
			<span class="cap">Nível</span>
			<b class="lt-tier"><Icon name="star" />{d.tier.name}{#if d.tier.bonus_bp}<small class="sec"> · +{pct(d.tier.bonus_bp)} de pontos</small>{/if}</b>
			{#if d.next_tier && d.next_missing !== null}
				<div class="meter" role="img" aria-label="{progress}% do caminho até {d.next_tier.name}"><i style="width:{progress}%"></i></div>
				<small class="sec">Faltam {d.next_missing.toLocaleString('pt-BR')} pontos em 12 meses para {d.next_tier.name}</small>
			{:else}<small class="sec">Nível mais alto do programa</small>{/if}
		</div>
	</div>

	{#if d.referral_url}
		<div class="card lt-ref">
			<div class="grow">
				<b>Link de indicação de {first}</b>
				<small class="sec">Quem agendar por ele e fechar a primeira comanda ganha {d.referred_points} pontos; {first} ganha {d.referrer_points}.</small>
				<code class="lt-url">{d.referral_url}</code>
			</div>
			<div class="lt-acts">
				<button class="btn" onclick={copy}><Icon name="copy" />Copiar</button>
				{#if waShare}<a class="btn" href={waShare} target="_blank" rel="noopener"><Icon name="msg" />Enviar para {first}</a>{/if}
			</div>
		</div>
	{/if}

	<div class="lt-grid">
		<section>
			<div class="lt-bar"><b>Trocar pontos</b>{#if d.can_adjust}<button class="btn ghost" onclick={() => { af = { dir: 'in', points: '', reason: '' }; aerr = {}; open = true; }}><Icon name="sliders" />Ajustar</button>{/if}</div>
			{#if !d.rewards.length}
				<p class="sec">Nenhum prêmio cadastrado. <a href="/marketing?visao=fidelidade">Criar prêmios</a></p>
			{:else}
				<ul class="lt-rw">
					{#each d.rewards as r (r.id)}
						{@const can = d.balance >= r.points}
						<li>
							<span class="grow"><b>{r.name}</b><small class="sec">{r.points.toLocaleString('pt-BR')} pontos{r.credit_cents ? ` · vira ${brl(r.credit_cents)} de crédito` : ' · brinde'}</small></span>
							{#if d.can_redeem}<button class="btn" class:pri={can} disabled={!can || !!busy || !d.enabled} onclick={() => redeem(r)}>{can ? 'Trocar' : `Faltam ${(r.points - d.balance).toLocaleString('pt-BR')}`}</button>{/if}
						</li>
					{/each}
				</ul>
			{/if}
			{#if d.referrals.length}
				<div class="lt-bar" style="margin-top:16px"><b>Indicações</b></div>
				<ul class="lt-rw">
					{#each d.referrals as r (r.id)}
						<li>
							<span class="grow">{#if r.referrer_id === clientId}Indicou <a href="/clientes/{r.referred_id}">{r.referred_name}</a>{:else}Indicada por <a href="/clientes/{r.referrer_id}">{r.referrer_name}</a>{/if}<small class="sec">{dateBR(r.created_at)}</small></span>
							<span class="tag"><i style="background:{r.status === 'rewarded' ? 'var(--st-conf)' : 'var(--st-agu)'}"></i>{r.status === 'rewarded' ? 'Premiada' : 'Aguardando 1ª visita'}</span>
						</li>
					{/each}
				</ul>
			{/if}
		</section>
		<section>
			<div class="lt-bar"><b>Extrato</b></div>
			{#if !d.history.length}
				<Empty text="Sem pontos ainda. Os pontos entram sozinhos quando a comanda de {first} é fechada." />
			{:else}
				<table class="tbl">
					<thead><tr><th>Data</th><th>Movimento</th><th class="num">Pontos</th></tr></thead>
					<tbody>
						{#each d.history as h (h.id)}
							<tr>
								<td class="sec">{dateTimeBR(h.created_at)}</td>
								<td>{KL[h.kind]}<div class="sec" style="font-size:12px">{h.reason}{h.expires_on ? ` · vence em ${dateBR(h.expires_on)}` : ''}</div></td>
								<td class="num" class:neg={h.points < 0}>{h.points > 0 ? '+' : '−'}{Math.abs(h.points).toLocaleString('pt-BR')}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			{/if}
		</section>
	</div>
{/if}

<Inspector bind:open title="Ajustar pontos" subtitle={name}>
	<form id="lt-af" class="stack" onsubmit={adjust}>
		<div class="grid2">
			<Field label="Movimento" id="lt-ad"><select id="lt-ad" class="inp" bind:value={af.dir}><option value="in">Dar pontos</option><option value="out">Tirar pontos</option></select></Field>
			<Field label="Pontos" id="lt-ap" error={aerr.points}><input id="lt-ap" class="inp" type="number" min="1" bind:value={af.points} /></Field>
		</div>
		<Field label="Motivo" id="lt-ar" error={aerr.reason} help="Fica no extrato e na auditoria."><input id="lt-ar" class="inp" bind:value={af.reason} maxlength="200" placeholder="Ex.: Presente de aniversário" /></Field>
		{#if aerr.form}<div class="banner err" role="alert">{aerr.form}</div>{/if}
	</form>
	{#snippet footer()}
		<button class="btn" onclick={() => (open = false)}>Cancelar</button>
		<button class="btn pri" type="submit" form="lt-af">Ajustar</button>
	{/snippet}
</Inspector>

<style>
	.lt-top { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 12px; margin-bottom: 12px; }
	.lt-bal { padding: 14px 16px; display: grid; gap: 4px; }
	.lt-n { font-size: 30px; font-weight: 700; letter-spacing: -0.02em; font-variant-numeric: tabular-nums; }
	.lt-tier { font-size: 20px; display: flex; align-items: center; gap: 6px; }
	.lt-tier small { font-size: 13px; font-weight: 400; }
	.lt-warn { color: var(--st-agu); display: inline-flex; align-items: center; gap: 4px; }
	.lt-ref { padding: 14px 16px; display: flex; gap: 12px; align-items: center; flex-wrap: wrap; margin-bottom: 16px; }
	.lt-ref small { display: block; margin: 2px 0 6px; }
	.lt-url { display: block; font-size: 13px; overflow-wrap: anywhere; color: var(--text2); }
	.lt-acts { display: flex; gap: 8px; flex-wrap: wrap; }
	.lt-grid { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1.2fr); gap: 20px; align-items: start; }
	@media (max-width: 900px) { .lt-grid { grid-template-columns: 1fr; } }
	.lt-bar { display: flex; align-items: center; justify-content: space-between; margin-bottom: 8px; min-height: 32px; }
	.lt-rw { list-style: none; margin: 0; padding: 0; }
	.lt-rw li { display: flex; align-items: center; gap: 10px; padding: 10px 0; border-top: 1px solid var(--sep); }
	.lt-rw li:first-child { border-top: 0; }
	.lt-rw small { display: block; }
	.lt-rw .grow, .lt-ref .grow { flex: 1; min-width: 0; }
</style>
