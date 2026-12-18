<script lang="ts">
	// Respostas rápidas da caixa de entrada (MK-07) e número do WhatsApp do salão.
	import { ApiError, get, post, put } from '#lib/api/client.ts';
	import type { InboxList, QuickList, QuickReply } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Field from '#lib/ui/Field.svelte';

	let { newSignal = 0 }: { newSignal?: number } = $props();
	const canEdit = $derived(session.can('marketing', 'edit'));
	const canNumber = $derived(canEdit && session.can('settings', 'edit'));
	let data = $state<QuickList | null>(null);
	let inbox = $state<InboxList | null>(null);
	let failed = $state(false);
	async function load() {
		try {
			[data, inbox] = await Promise.all([get<QuickList>('/quick-replies'), get<InboxList>('/inbox?status=closed&q=__none__')]);
			number = inbox.phone_number_id ?? '';
			failed = false;
		} catch {
			failed = true;
		}
	}
	load();

	let number = $state('');
	let numErr = $state('');
	async function saveNumber() {
		numErr = '';
		try {
			await put('/inbox/settings', { phone_number_id: number.trim() || null });
			toasts.show(number.trim() ? 'Número salvo' : 'Recebimento desligado');
			if (inbox) inbox.phone_number_id = number.trim() || null;
		} catch (x) {
			numErr = x instanceof ApiError ? x.message : 'Não foi possível salvar.';
		}
	}

	type Draft = { id: string | null; shortcut: string; title: string; body: string; active: boolean; version: number | null };
	let cur = $state<Draft | null>(null);
	let errs = $state<Record<string, string>>({});
	let busy = $state(false);
	let lastSignal = 0;
	$effect(() => {
		if (newSignal !== lastSignal) {
			lastSignal = newSignal;
			if (newSignal) open(null);
		}
	});
	function open(r: QuickReply | null) {
		errs = {};
		cur = r
			? { id: r.id, shortcut: r.shortcut, title: r.title, body: r.body, active: r.active, version: r.version }
			: { id: null, shortcut: '', title: '', body: '', active: true, version: null };
	}
	let bodyEl = $state<HTMLTextAreaElement>();
	function insertVar(v: string) {
		if (!cur) return;
		const el = bodyEl;
		const at = el?.selectionStart ?? cur.body.length;
		cur.body = `${cur.body.slice(0, at)}{${v}}${cur.body.slice(el?.selectionEnd ?? at)}`;
		requestAnimationFrame(() => {
			el?.focus();
			el?.setSelectionRange(at + v.length + 2, at + v.length + 2);
		});
	}
	async function save(active = cur?.active ?? true) {
		if (!cur) return;
		busy = true;
		errs = {};
		const body = { shortcut: cur.shortcut, title: cur.title, body: cur.body, active, version: cur.version };
		try {
			if (cur.id) await put(`/quick-replies/${cur.id}`, body);
			else await post('/quick-replies', body);
			toasts.show(!cur.id ? 'Resposta criada' : active ? 'Resposta salva' : 'Resposta arquivada');
			cur = null;
			load();
		} catch (x) {
			if (x instanceof ApiError && x.field) errs = { [x.field]: x.message };
			else toasts.error(x);
		} finally {
			busy = false;
		}
	}
	const sample = (t: string) =>
		t
			.replaceAll('{primeiro_nome}', 'Beatriz')
			.replaceAll('{cliente}', 'Beatriz Souza')
			.replaceAll('{salao}', session.me?.tenant.name ?? 'Salão')
			.replaceAll('{endereco_salao}', 'Rua das Flores, 120')
			.replaceAll('{link_agendar}', `https://…/s/${session.me?.tenant.slug ?? 'salao'}`)
			.replaceAll('{atendente}', session.me?.user.full_name.split(' ')[0] ?? 'Ana');
</script>

{#if failed}
	<Empty text="Não foi possível carregar as respostas rápidas."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !data || !inbox}
	<div class="skeleton" style="height:320px"></div>
{:else}
	<div class="qr-grid">
		<section>
			<h3 class="qr-h">Respostas rápidas</h3>
			<p class="sec qr-p">Na conversa, digite <b>/</b> e o atalho para usar uma resposta. As variáveis entre chaves são trocadas pelo nome da cliente, do salão e de quem está respondendo.</p>
			{#if !data.items.length}
				<Empty text="Nenhuma resposta rápida ainda.">{#if canEdit}<button class="btn pri" onclick={() => open(null)}><Icon name="plus" />Nova resposta</button>{/if}</Empty>
			{:else}
				<div class="list card">
					{#each data.items as r (r.id)}
						<button class="li qr-li" class:off={!r.active} onclick={() => canEdit && open(r)} disabled={!canEdit}>
							<span class="qr-sc">/{r.shortcut}</span>
							<span class="grow" style="min-width:0"><b>{r.title}</b>{#if !r.active} <span class="tag">Arquivada</span>{/if}<span class="sec qr-body">{r.body}</span></span>
							{#if canEdit}<Icon name="r" />{/if}
						</button>
					{/each}
				</div>
			{/if}
		</section>
		<section>
			<h3 class="qr-h">WhatsApp do salão</h3>
			<div class="card qr-card">
				{#if inbox.simulated}
					<div class="banner warn" role="status"><Icon name="alert" />Nenhum provedor de WhatsApp conectado neste servidor. Enquanto isso, a caixa funciona em modo simulado.</div>
				{/if}
				<Field label="Id do número (Cloud API da Meta)" id="wa-num" error={numErr}
					help="Fica no painel da Meta, em WhatsApp > Configuração da API. As mensagens que chegarem nesse número entram em Conversas.">
					<input id="wa-num" class="inp" inputmode="numeric" bind:value={number} disabled={!canNumber} placeholder="Ex.: 109876543210987" />
				</Field>
				{#if canNumber}<button class="btn" onclick={saveNumber}>Salvar número</button>{:else}<p class="sec">Só quem altera as configurações da empresa muda o número.</p>{/if}
				<p class="sec qr-p">Regra do WhatsApp: o salão só pode responder com texto livre até 24 horas depois da última mensagem da cliente. Depois disso, valem os lembretes e automações com modelo aprovado.</p>
			</div>
		</section>
	</div>
{/if}

<Inspector open={!!cur} title={cur?.id ? 'Editar resposta' : 'Nova resposta rápida'} onclose={() => (cur = null)}>
	{#if cur}
		<Field label="Atalho" id="qr-sc" error={errs.shortcut} help="Letras sem acento, números ou hífen. Na conversa: /{cur.shortcut || 'atalho'}">
			<input id="qr-sc" class="inp" bind:value={cur.shortcut} maxlength="25" autocapitalize="off" />
		</Field>
		<Field label="Título" id="qr-t" error={errs.title}><input id="qr-t" class="inp" bind:value={cur.title} maxlength="60" /></Field>
		<Field label="Texto" id="qr-b" error={errs.body}>
			<textarea id="qr-b" class="inp" rows="5" bind:this={bodyEl} bind:value={cur.body} maxlength="1000"></textarea>
		</Field>
		<div class="qr-vars">
			{#each data?.variables ?? [] as [v, label] (v)}
				<button class="btn sm" title={label} onclick={() => insertVar(v)}>{`{${v}}`}</button>
			{/each}
		</div>
		{#if cur.body.trim()}
			<span class="cap">Prévia</span>
			<div class="qr-prev">{sample(cur.body)}</div>
		{/if}
	{/if}
	{#snippet footer()}
		{#if cur?.id}
			<button class="btn" disabled={busy} onclick={() => save(!cur!.active)}>{cur.active ? 'Arquivar' : 'Reativar'}</button>
		{/if}
		<span class="sp"></span>
		<button class="btn" onclick={() => (cur = null)}>Cancelar</button>
		<button class="btn pri" disabled={busy} onclick={() => save()}>Salvar</button>
	{/snippet}
</Inspector>

<style>
	.qr-grid { display: grid; grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr); gap: 20px; align-items: start; }
	@media (max-width: 900px) { .qr-grid { grid-template-columns: 1fr; } }
	.qr-h { margin: 0 0 4px; font-size: 17px; }
	.qr-p { margin: 0 0 12px; line-height: 1.45; }
	.qr-li { width: 100%; text-align: left; border: 0; background: none; font: inherit; color: inherit; cursor: pointer; align-items: flex-start; }
	.qr-li:disabled { cursor: default; }
	.qr-li.off { opacity: 0.6; }
	.qr-sc { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 13px; color: var(--accent); min-width: 90px; padding-top: 1px; }
	.qr-body { display: block; font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.qr-card { padding: 16px; display: grid; gap: 12px; }
	.qr-card .qr-p { margin: 0; }
	.qr-vars { display: flex; flex-wrap: wrap; gap: 6px; }
	.qr-vars .btn { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 12px; }
	.qr-prev { background: color-mix(in srgb, var(--st-conf) 16%, var(--surface)); border-radius: 14px 14px 4px 14px; padding: 10px 14px; white-space: pre-wrap; line-height: 1.4; }
</style>
