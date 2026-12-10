<script lang="ts">
	// Google e Instagram (MK-13): Reserve with Google, link de agendamento no
	// Perfil da Empresa e botão Reservar do Instagram, com as pendências de
	// cada canal e as reservas que vieram de cada um.
	import { ApiError, get, post, put } from '#lib/api/client.ts';
	import type { FeedPreview, ListingChannel, ListingView } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateTimeBR } from '#lib/format.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';

	let data = $state<ListingView | null>(null);
	let failed = $state(false);
	async function load() {
		try {
			data = await get<ListingView>('/listings');
			failed = false;
		} catch {
			failed = true;
		}
	}
	load();

	let busy = $state('');
	async function toggle(ch: ListingChannel, on: boolean) {
		if (!data) return;
		const s: Record<string, boolean> = {};
		for (const c of data.channels) s[c.channel] = c.channel === ch.channel ? on : c.enabled;
		busy = ch.channel;
		try {
			data = await put<ListingView>('/listings/settings', s);
			const now = data.channels.find((c) => c.channel === ch.channel)!;
			if (!on) toasts.show(`${ch.label}: desligado`);
			else if (now.status === 'live') toasts.show(`${ch.label}: no ar`);
			else if (now.status === 'error') toasts.error(now.error ?? 'Não foi possível publicar.');
			else toasts.show(`${ch.label}: em análise no parceiro`);
		} catch (x) {
			toasts.error(x instanceof ApiError ? x.message : x);
			await load();
		} finally {
			busy = '';
		}
	}
	async function sync() {
		busy = 'sync';
		try {
			data = await post<ListingView>('/listings/sync', {});
			toasts.show('Dados enviados de novo aos parceiros');
		} catch (x) {
			toasts.error(x);
		} finally {
			busy = '';
		}
	}
	function copy(link: string) {
		navigator.clipboard?.writeText(link).then(() => toasts.show('Link copiado'));
	}

	let feedOpen = $state(false);
	let feed = $state<FeedPreview | null>(null);
	let feedFailed = $state(false);
	async function openFeed() {
		feedOpen = true;
		feed = null;
		feedFailed = false;
		try {
			feed = await get<FeedPreview>('/listings/feed?days=3');
		} catch {
			feedFailed = true;
		}
	}

	const ST: Record<string, [string, string]> = {
		off: ['Desligado', 'var(--st-fat)'],
		pending: ['Em análise', 'var(--st-agu)'],
		live: ['No ar', 'var(--st-conf)'],
		error: ['Com problema', 'var(--danger)']
	};
	const ABOUT: Record<string, { text: string; steps: string[] }> = {
		google_booking: {
			text: 'O botão Reservar aparece no Google Maps e na Busca. O Google consulta os horários livres da agenda online e a reserva entra confirmada, com aviso para a equipe.',
			steps: ['Os horários, preços e regras vêm da reserva online.', 'A cliente pode cancelar pelo Google dentro do prazo de cancelamento online.', 'Remarcar é pela página do salão.']
		},
		google_profile: {
			text: 'Link de agendamento no seu Perfil da Empresa no Google. Quem agenda por ele fica marcado como vindo do Google.',
			steps: ['No Perfil da Empresa, abra Editar perfil > Reservas.', 'Cole o link abaixo como "Link de agendamento".', 'Salve. O Google pode levar alguns dias para mostrar.']
		},
		instagram: {
			text: 'Botão Reservar no perfil do Instagram, que abre a página do salão. As reservas ficam marcadas como vindas do Instagram.',
			steps: ['No Instagram, abra Editar perfil > Botões de ação.', 'Escolha Reservar e cole o link abaixo.', 'Salve. O botão aparece embaixo da bio.']
		}
	};
	const ORIGINS: [string, string][] = [['online', 'Página do salão'], ['google', 'Google'], ['instagram', 'Instagram'], ['whatsapp', 'Assistente do WhatsApp']];
	const count = (o: string) => data?.origins.find((x) => x.origin === o)?.appointments ?? 0;
	const pending = $derived(data ? data.checks.filter((c) => !c.ok) : []);
</script>

{#if failed}
	<Empty text="Não foi possível carregar Google e Instagram."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !data}
	<div class="skeleton" style="height:320px"></div>
{:else}
	<div class="kpis" style="grid-template-columns:repeat(auto-fit,minmax(150px,1fr))">
		{#each ORIGINS as [k, label] (k)}
			<div class="kpi"><span class="cap">{label}</span><span class="v">{count(k)}</span><small>Agendamentos em 30 dias</small></div>
		{/each}
	</div>

	{#if data.simulated}
		<div class="banner" role="status"><Icon name="globe" />O cadastro do Mayas como parceiro do Google e da Meta ainda não foi feito, então a publicação está simulada. Os links do Perfil da Empresa e do Instagram já funcionam.</div>
	{/if}

	<div class="li-grid">
		<div class="li-col">
			{#each data.channels as ch (ch.channel)}
				{@const st = ST[ch.status] ?? ST.off!}
				<section class="card li-box">
					<div class="li-head">
						<span class="li-ic" aria-hidden="true"><Icon name={ch.channel === 'instagram' ? 'star' : ch.channel === 'google_booking' ? 'cal' : 'globe'} /></span>
						<div class="li-t"><b>{ch.label}</b><span class="tag"><i style="background:{st[1]}"></i>{st[0]}</span></div>
						<input type="checkbox" class="sw" aria-label="Ligar {ch.label}" checked={ch.enabled} disabled={!data.can_edit || busy !== '' || (!ch.enabled && ch.missing.length > 0)} onchange={(e) => toggle(ch, e.currentTarget.checked)} />
					</div>
					<p class="sec li-p">{ABOUT[ch.channel]!.text}</p>
					{#if ch.status === 'error' && ch.error}<div class="banner err" role="alert">{ch.error}</div>{/if}
					{#if !ch.enabled && ch.missing.length}
						<p class="li-miss"><Icon name="alert" />Para ligar, falta: {ch.missing.join(', ').toLowerCase()}.</p>
					{/if}
					{#if ch.channel !== 'google_booking'}
						<div class="li-link">
							<input class="inp" readonly value={ch.link} aria-label="Link para {ch.label}" onfocus={(e) => e.currentTarget.select()} />
							<button class="btn" onclick={() => copy(ch.link)}><Icon name="copy" /><span class="opt">Copiar</span></button>
						</div>
					{/if}
					<ol class="sec li-steps">{#each ABOUT[ch.channel]!.steps as s0, i (i)}<li>{s0}</li>{/each}</ol>
					{#if ch.synced_at && ch.enabled}<small class="sec">Enviado ao parceiro em {dateTimeBR(ch.synced_at)}</small>{/if}
				</section>
			{/each}
		</div>

		<div class="li-col">
			<section class="card li-box">
				<b>O que os parceiros pedem</b>
				{#if !pending.length}
					<p class="sec li-p">Tudo pronto: página, reserva online, endereço e telefone.</p>
				{/if}
				<ul class="li-checks">
					{#each data.checks as c (c.key)}
						<li class:ok={c.ok}>
							<span class="li-dot" aria-hidden="true"><Icon name={c.ok ? 'check' : 'alert'} /></span>
							<span class="grow">{c.label}<small class="sec">{c.needed_by.length === 3 ? 'Todos os canais' : c.needed_by.length === 1 ? 'Só Reserve with Google' : 'Canais do Google'}</small></span>
							{#if !c.ok}<a class="btn ghost" href={c.fix}>Resolver</a>{/if}
						</li>
					{/each}
				</ul>
			</section>
			<section class="card li-box">
				<b>Dados enviados ao Google</b>
				<p class="sec li-p">Nome, endereço, telefone, serviços com preço e duração, e os horários livres da agenda online. Mudou algo? Envie de novo.</p>
				<div style="display:flex;gap:8px;flex-wrap:wrap">
					<button class="btn" onclick={openFeed}><Icon name="eye" />Ver o que o Google recebe</button>
					{#if data.can_edit && data.channels.some((c) => c.enabled)}<button class="btn" disabled={busy !== ''} onclick={sync}><Icon name="refresh" />Enviar de novo</button>{/if}
				</div>
				<small class="sec">Id do salão no Google: <code>{data.merchant_id}</code>{data.booking_server ? '' : ' · servidor de reservas ainda não configurado na plataforma'}</small>
			</section>
			{#if !data.can_edit}<p class="sec">Só quem edita o Marketing liga ou desliga os canais.</p>{/if}
		</div>
	</div>
{/if}

<Inspector bind:open={feedOpen} title="O que o Google recebe" subtitle="Feeds do Actions Center">
	{#if feedFailed}
		<Empty text="Não foi possível montar os dados." />
	{:else if !feed}
		<div class="skeleton" style="height:240px"></div>
	{:else}
		{@const m = feed.merchant as { name: string; telephone: string; category: string; geo: { address: Record<string, string> } }}
		<div class="stack">
			<div><b>{m.name}</b><div class="sec">{m.geo.address.street_address}, {m.geo.address.locality} - {m.geo.address.region}, CEP {m.geo.address.postal_code}</div><div class="sec">{m.telephone || 'Sem telefone'}</div></div>
			<div>
				<b>Serviços ({feed.services.length})</b>
				{#if !feed.services.length}<p class="sec">Nenhum serviço na agenda online.</p>{/if}
				<ul class="li-feed">
					{#each feed.services as s0, i (i)}
						{@const s = s0 as { name: string; duration_sec: number; price?: { price_micros: number } }}
						<li><span class="grow">{s.name}</span><span class="sec">{Math.round(s.duration_sec / 60)} min</span><span>{s.price ? brl(Math.round(s.price.price_micros / 10_000)) : 'Sob consulta'}</span></li>
					{/each}
				</ul>
			</div>
			<p class="sec" style="margin:0">{feed.availability.length} horários livres nos próximos 3 dias.</p>
		</div>
	{/if}
	{#snippet footer()}<button class="btn" onclick={() => (feedOpen = false)}>Fechar</button>{/snippet}
</Inspector>

<style>
	.li-grid { display: grid; grid-template-columns: minmax(0, 1.3fr) minmax(0, 1fr); gap: 16px; align-items: start; margin-top: 16px; }
	@media (max-width: 1000px) { .li-grid { grid-template-columns: 1fr; } }
	.li-col { display: grid; gap: 16px; }
	.li-box { padding: 16px; display: grid; gap: 10px; }
	.li-head { display: flex; align-items: center; gap: 12px; }
	.li-ic { width: 36px; height: 36px; border-radius: 10px; display: grid; place-items: center; background: color-mix(in srgb, var(--accent) 12%, var(--surface)); color: var(--accent); flex: none; }
	.li-t { flex: 1; min-width: 0; display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
	.li-p { margin: 0; font-size: 14px; line-height: 1.5; }
	.li-miss { margin: 0; font-size: 13px; display: flex; gap: 6px; align-items: center; color: var(--text2); }
	.li-link { display: flex; gap: 8px; }
	.li-link .inp { flex: 1; min-width: 0; margin: 0; font-size: 13px; }
	.li-steps { margin: 0; padding-left: 18px; font-size: 13px; line-height: 1.6; }
	.li-checks { list-style: none; margin: 0; padding: 0; display: grid; }
	.li-checks li { display: flex; align-items: center; gap: 10px; padding: 8px 0; border-top: 1px solid var(--sep); }
	.li-checks li:first-child { border-top: 0; }
	.li-checks small { display: block; font-size: 12px; }
	.li-checks .grow { flex: 1; min-width: 0; }
	.li-dot { color: var(--st-agu); display: grid; }
	.li-checks li.ok .li-dot { color: var(--st-conf); }
	.li-feed { list-style: none; margin: 6px 0 0; padding: 0; display: grid; gap: 6px; font-size: 14px; }
	.li-feed li { display: flex; gap: 10px; }
	.li-feed .grow { flex: 1; min-width: 0; }
</style>
