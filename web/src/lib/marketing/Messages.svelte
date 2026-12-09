<script lang="ts">
	// Central de saúde das mensagens (MK-06): enviadas, entregues, lidas e
	// falhas; alerta e reenvio por SMS.
	import { page } from '$app/state';
	import { ApiError, get, post, put, qs } from '#lib/api/client.ts';
	import type { MessageCenter, OutMessage } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dateTimeBR } from '#lib/format.ts';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import { CHANNEL_LABEL, STATUS_DOT, STATUS_LABEL, kindLabel } from './labels.ts';

	const canEdit = $derived(session.can('marketing', 'edit'));
	let data = $state<MessageCenter | null>(null);
	let failed = $state(false);
	let status = $state<'' | 'failed' | 'queued'>((page.url.searchParams.get('status') as 'failed') || '');
	let days = $state(7);
	async function load() {
		try {
			data = await get<MessageCenter>(`/messages${qs({ status: status || null, days })}`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void status;
		void days;
		load();
	});
	const pct = (bp: number) => `${(bp / 100).toLocaleString('pt-BR', { maximumFractionDigits: 1 })}%`;
	const pending = $derived(data?.failures_by_kind.reduce((s, k) => s + k.n, 0) ?? 0);

	async function setFallback(on: boolean) {
		try {
			await put('/messages/settings', { sms_fallback: on });
			if (data) data.sms_fallback = on;
			toasts.show(on ? 'Reenvio por SMS ligado' : 'Reenvio por SMS desligado');
		} catch (x) {
			toasts.error(x);
		}
	}

	let cur = $state<OutMessage | null>(null);
	let busy = $state(false);
	let err = $state('');
	async function resend(channel: 'whatsapp' | 'sms') {
		if (!cur) return;
		busy = true;
		err = '';
		try {
			await post(`/messages/${cur.id}/resend`, { channel });
			toasts.show(channel === 'sms' ? 'Reenviada por SMS' : 'Reenviada por WhatsApp');
			cur = null;
			load();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível reenviar.';
		} finally {
			busy = false;
		}
	}
	const steps = (m: OutMessage): [string, string | null][] => [
		['Criada', m.created_at],
		['Enviada', m.sent_at],
		['Entregue', m.delivered_at],
		['Lida', m.read_at],
		...(m.failed_at ? ([['Falhou', m.failed_at]] as [string, string | null][]) : [])
	];
</script>

{#if failed}
	<Empty text="Não foi possível carregar as mensagens."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !data}
	<div class="skeleton" style="height:320px"></div>
{:else}
	{@const h = data.health}
	{#if pending > 0}
		<div class="banner err card" style="margin-bottom:12px;border-radius:12px" role="alert">
			<Icon name="alert" /><span class="grow">{pending} {pending === 1 ? 'mensagem falhou e não foi reenviada' : 'mensagens falharam e não foram reenviadas'}: {data.failures_by_kind.map((k) => `${kindLabel(k.kind)} (${k.n})`).join(', ')}.</span>
			{#if status !== 'failed'}<button class="btn sm" onclick={() => (status = 'failed')}>Ver falhas</button>{/if}
		</div>
	{/if}
	{#if data.simulated}
		<div class="banner warn card" style="margin-bottom:12px;border-radius:12px" role="status">
			<Icon name="alert" />Nenhum WhatsApp conectado: as mensagens ficam como simuladas até o provedor ser configurado.
		</div>
	{/if}
	<div class="msg-mets">
		<div class="card met"><span class="cap">Enviadas</span><b>{h.sent + h.delivered + h.read + h.simulated}</b><span class="d">{h.simulated ? `${h.simulated} ${h.simulated === 1 ? 'simulada' : 'simuladas'}` : `Últimos ${days} dias`}</span></div>
		<div class="card met"><span class="cap">Entregues</span><b>{h.delivered + h.read}</b><span class="d">{h.sent + h.delivered + h.read ? pct(h.delivery_bp) : '—'} das enviadas</span></div>
		<div class="card met"><span class="cap">Lidas</span><b>{h.read}</b><span class="d">Pelo aviso do WhatsApp</span></div>
		<div class="card met"><span class="cap">Falhas</span><b class:neg={h.failed > 0}>{h.failed}</b><span class="d">{pct(h.failure_bp)} do total</span></div>
		<div class="card met"><span class="cap">Na fila</span><b>{h.queued}</b><span class="d">Saem em até 1 minuto</span></div>
	</div>
	<div class="fin-bar" style="flex-wrap:wrap;gap:12px">
		<Seg label="Status" bind:value={status} options={[['', 'Todas'], ['failed', 'Falhas'], ['queued', 'Na fila']]} />
		<select class="inp" style="width:auto" aria-label="Período" bind:value={days}>
			<option value={1}>Hoje</option><option value={7}>7 dias</option><option value={30}>30 dias</option><option value={90}>90 dias</option>
		</select>
		<span class="sp"></span>
		<label class="sw-row" style="min-height:0"><span>Reenviar por SMS quando o WhatsApp falhar</span><input type="checkbox" class="sw" checked={data.sms_fallback} disabled={!canEdit} onchange={(e) => setFallback(e.currentTarget.checked)} /></label>
	</div>
	{#if !data.items.length}
		<Empty text={status === 'failed' ? 'Nenhuma falha no período. Tudo certo.' : 'Nenhuma mensagem no período.'} />
	{:else}
		<table class="tbl">
			<thead><tr><th>Status</th><th>Para</th><th class="opt">Tipo</th><th class="opt">Canal</th><th>Quando</th></tr></thead>
			<tbody>
				{#each data.items as m (m.id)}
					<tr onclick={() => ((cur = m), (err = ''))}>
						<td><span class="tag"><i style="background:{STATUS_DOT[m.status]}"></i>{STATUS_LABEL[m.status]}</span>{#if m.resent_at}<div class="sec" style="font-size:12px">Reenviada</div>{/if}</td>
						<td>{m.client_name ?? m.recipient}<div class="sec mob-only" style="font-size:12px">{kindLabel(m.kind)} · {CHANNEL_LABEL[m.channel]}</div></td>
						<td class="opt">{kindLabel(m.kind)}</td>
						<td class="opt">{CHANNEL_LABEL[m.channel]}</td>
						<td class="sec">{dateTimeBR(m.created_at)}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
{/if}

<Inspector open={!!cur} title={cur ? kindLabel(cur.kind) : ''} subtitle={cur ? `${cur.client_name ?? cur.recipient} · ${CHANNEL_LABEL[cur.channel]}` : ''} onclose={() => (cur = null)}>
	{#if cur}
		{@const m = cur}
		<div class="msg-bubble">{m.body}</div>
		<ol class="msg-steps">
			{#each steps(m) as [label, at] (label)}
				<li class:done={!!at} class:fail={label === 'Falhou'}><span>{label}</span><span class="sec">{at ? dateTimeBR(at) : '—'}</span></li>
			{/each}
		</ol>
		{#if m.status === 'simulated'}<p class="sec">Registrada como simulada: nenhum provedor de WhatsApp está conectado.</p>{/if}
		{#if m.error}<div class="banner err" role="alert">Motivo: {m.error}</div>{/if}
		<div class="list card">
			<div class="li"><div class="grow">Número</div><span class="v">{m.recipient}</span></div>
			<div class="li"><div class="grow">Tentativas</div><span class="v">{m.attempts}</span></div>
		</div>
		{#if err}<div class="banner err" role="alert">{err}</div>{/if}
		{#if canEdit && m.status !== 'queued' && !m.resent_at}
			<div style="display:flex;gap:8px;flex-wrap:wrap">
				<button class="btn pri" disabled={busy} onclick={() => resend('sms')}><Icon name="send" />Reenviar por SMS</button>
				<button class="btn" disabled={busy} onclick={() => resend('whatsapp')}><Icon name="repeat" />Tentar WhatsApp de novo</button>
			</div>
		{:else if m.resent_at}
			<p class="sec">Reenviada em {dateTimeBR(m.resent_at)}.</p>
		{/if}
	{/if}
</Inspector>

<style>
	.msg-mets { display: grid; grid-template-columns: repeat(5, minmax(0, 1fr)); gap: 12px; margin-bottom: 16px; }
	@media (max-width: 900px) { .msg-mets { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
	.msg-bubble { background: color-mix(in srgb, var(--st-conf) 14%, var(--surface)); border-radius: 14px 14px 14px 4px; padding: 10px 14px; white-space: pre-wrap; line-height: 1.4; }
	.msg-steps { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
	.msg-steps li { display: flex; justify-content: space-between; gap: 12px; padding-left: 18px; position: relative; color: var(--text2); }
	.msg-steps li::before { content: ''; position: absolute; left: 0; top: 6px; width: 8px; height: 8px; border-radius: 50%; background: var(--fill2); }
	.msg-steps li.done { color: var(--text); }
	.msg-steps li.done::before { background: var(--st-conf); }
	.msg-steps li.fail::before { background: var(--danger); }
</style>
