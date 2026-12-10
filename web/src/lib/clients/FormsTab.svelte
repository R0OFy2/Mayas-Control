<script lang="ts">
	// Anamneses e termos da cliente (AN-02): gerar a ficha, mandar o link por
	// WhatsApp ou abrir no tablet, ver as respostas, baixar o PDF.
	import { get, post } from '#lib/api/client.ts';
	import type { ClientFormDetail, ClientForms, FormLink, FormTemplate } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { brl, dateBR, dateTimeBR } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	let { clientId, canEdit, hasPhone, onchange }: { clientId: string; canEdit: boolean; hasPhone: boolean; onchange?: () => void } = $props();

	let data = $state<ClientForms | null>(null);
	let failed = $state(false);
	let templates = $state<FormTemplate[]>([]);
	const form = new FormState();

	async function load() {
		try {
			data = await get<ClientForms>(`/clients/${clientId}/forms`);
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void clientId;
		load();
	});

	const STATUS = { pending: ['Aguardando a cliente', 'var(--st-agu)'], signed: ['Assinada', 'var(--st-conf)'], cancelled: ['Cancelada', 'var(--st-fat)'] } as const;

	// ---- nova ficha ----
	let newOpen = $state(false);
	let nf = $state({ template_id: '', appointment_id: '' });
	let link = $state<FormLink | null>(null);
	async function openNew() {
		link = null;
		nf = { template_id: '', appointment_id: '' };
		newOpen = true;
		if (!templates.length) templates = (await get<FormTemplate[]>('/form-templates').catch(() => [])).filter((t) => t.active);
	}
	const chosen = $derived(templates.find((t) => t.id === nf.template_id));
	async function create(send: boolean) {
		const r = await form.run(() => post<FormLink>(`/clients/${clientId}/forms`, { template_id: nf.template_id, appointment_id: nf.appointment_id || null, send }), send ? 'Link enviado pelo WhatsApp' : 'Ficha criada');
		if (r) {
			link = r;
			if (!send) openHere(r.url);
			load();
			onchange?.();
		}
	}
	function openHere(url: string) {
		window.open(new URL(url).pathname, '_blank', 'noopener');
	}
	async function copy(url: string) {
		await navigator.clipboard?.writeText(url).catch(() => {});
		toasts.show('Link copiado');
	}

	// ---- ver ----
	let det = $state<ClientFormDetail | null>(null);
	let viewOpen = $state(false);
	let viewLink = $state('');
	async function openForm(id: string) {
		viewLink = '';
		try {
			det = await get<ClientFormDetail>(`/client-forms/${id}`);
			viewOpen = true;
		} catch (e) {
			toasts.error(e);
		}
	}
	async function resend(send: boolean) {
		if (!det) return;
		const r = await form.run(() => post<FormLink>(`/client-forms/${det!.form.id}/link`, { send }), send ? 'Link reenviado' : 'Novo link gerado');
		if (r) {
			viewLink = r.url;
			if (!send) openHere(r.url);
			load();
		}
	}
	async function cancel() {
		if (!det) return;
		const reason = await dialog.reason('Cancelar esta ficha?', 'O link deixa de abrir. Diga o motivo, que fica no histórico.', 'Cancelar ficha');
		if (reason === null) return;
		const r = await form.run(() => post(`/client-forms/${det!.form.id}/cancel`, { reason }), 'Ficha cancelada');
		if (r) {
			viewOpen = false;
			load();
		}
	}
</script>

{#if canEdit}
	<div class="row-flex" style="margin-bottom:12px">
		<span class="help grow">Anamnese e termos que a cliente preenche e assina pelo celular, antes do atendimento.</span>
		<button class="btn pri" onclick={openNew}><Icon name="plus" />Nova ficha</button>
	</div>
{/if}

{#if failed}
	<Empty text="Não foi possível carregar as fichas. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !data}
	<div class="skeleton" style="height:140px"></div>
{:else}
	{#if data.alerts.length}
		<div class="card alerts" role="note" aria-label="Alertas da anamnese">
			<Icon name="alert" />
			<div><b>Atenção antes do atendimento</b><ul>{#each data.alerts as a (a)}<li>{a}</li>{/each}</ul></div>
		</div>
	{/if}
	{#if !data.forms.length}
		<Empty text="Nenhuma anamnese ou termo ainda. Envie o link e a cliente responde pelo celular, ou abra no tablet do salão." >
			{#if canEdit}<button class="btn pri" onclick={openNew}><Icon name="plus" />Nova ficha</button>{/if}
		</Empty>
	{:else}
		<div class="list card">
			{#each data.forms as f (f.id)}
				<button class="li row-btn" onclick={() => openForm(f.id)}>
					<Icon name={f.kind === 'anamnesis' ? 'flask' : 'file'} />
					<span class="grow">
						<b>{f.title}</b>
						<small>
							{#if f.status === 'signed'}Assinada em {dateTimeBR(f.signed_at)}{:else if f.status === 'cancelled'}Cancelada em {dateBR(f.cancelled_at)}{:else if f.sent_at}Enviada em {dateTimeBR(f.sent_at)}{:else}Criada em {dateTimeBR(f.created_at)}{/if}
							{#if f.alert_count} · {f.alert_count} {f.alert_count === 1 ? 'alerta' : 'alertas'}{/if}
							{#if f.erased_at} · conteúdo apagado (LGPD){/if}
						</small>
					</span>
					<span class="tag"><i style="background:{STATUS[f.status][1]}"></i>{STATUS[f.status][0]}</span>
				</button>
			{/each}
		</div>
	{/if}
{/if}

<Inspector bind:open={newOpen} title="Nova ficha" subtitle="Anamnese ou documento para assinar">
	{#if link}
		<div class="stack">
			<div class="banner ok" role="status">{link.queued ? 'Link enviado pelo WhatsApp da cliente.' : 'Ficha criada. Abra no tablet ou copie o link.'}</div>
			{#if link.missing.length}<div class="banner warn" role="status">Ficaram em branco no documento: {link.missing.map((m) => `{${m}}`).join(', ')}. Complete o cadastro da cliente ou do salão e gere de novo, se precisar.</div>{/if}
			<div class="row-flex" style="flex-wrap:nowrap"><input class="inp" style="flex:1;min-width:0" readonly value={link.url} aria-label="Link da ficha" /><button class="btn sm" onclick={() => copy(link!.url)}><Icon name="copy" />Copiar</button></div>
			<p class="help">O link vale por 7 dias.</p>
		</div>
	{:else}
		<div class="stack">
			<Field label="Modelo" id="nf-t" error={form.errors.template_id} help={chosen?.description || 'Os modelos ficam em Configurações > Anamneses e documentos.'}>
				<select id="nf-t" class="inp" bind:value={nf.template_id}>
					<option value="">Escolha</option>
					<optgroup label="Anamneses">{#each templates.filter((t) => t.kind === 'anamnesis') as t (t.id)}<option value={t.id}>{t.name}</option>{/each}</optgroup>
					<optgroup label="Termos e documentos">{#each templates.filter((t) => t.kind === 'document') as t (t.id)}<option value={t.id}>{t.name}</option>{/each}</optgroup>
				</select>
			</Field>
			{#if chosen?.kind === 'document'}
				<Field label="Atendimento" id="nf-a" error={form.errors.appointment_id} help="Preenche {'{servico}'}, {'{profissional}'} e {'{valor}'}.">
					<select id="nf-a" class="inp" bind:value={nf.appointment_id}>
						<option value="">Nenhum</option>
						{#each data?.appointments ?? [] as a (a.id)}<option value={a.id}>{dateBR(a.starts_at)} · {a.services} · {a.professionals} · {brl(a.total_cents)}</option>{/each}
					</select>
				</Field>
			{/if}
		</div>
	{/if}
	{#snippet footer()}
		{#if link}
			<button class="btn" onclick={() => (newOpen = false)}>Fechar</button>
			<button class="btn pri" onclick={() => openHere(link!.url)}>Abrir no tablet</button>
		{:else}
			<button class="btn" onclick={() => create(false)} disabled={form.busy || !nf.template_id}>Abrir no tablet</button>
			<button class="btn pri" onclick={() => create(true)} disabled={form.busy || !nf.template_id || !hasPhone} title={hasPhone ? '' : 'A cliente não tem celular cadastrado'}><Icon name="msg" />Enviar por WhatsApp</button>
		{/if}
	{/snippet}
</Inspector>

<Inspector bind:open={viewOpen} title={det?.form.title ?? 'Ficha'} subtitle={det ? STATUS[det.form.status][0] : ''}>
	{#if det}
		{@const f = det.form}
		{#if f.erased_at}<div class="banner" role="status">Conteúdo apagado em {dateBR(f.erased_at)} na anonimização da cliente (LGPD).</div>{/if}
		{#if det.alerts.length}<div class="card alerts" role="note"><Icon name="alert" /><div><b>Alertas</b><ul>{#each det.alerts as a (a)}<li>{a}</li>{/each}</ul></div></div>{/if}
		{#if f.status === 'pending'}
			<p class="help">A cliente ainda não {f.kind === 'anamnesis' ? 'respondeu' : 'assinou'}. {f.sent_at ? `Link enviado em ${dateTimeBR(f.sent_at)}.` : ''}</p>
			{#if viewLink}<div class="row-flex" style="flex-wrap:nowrap;margin-bottom:10px"><input class="inp" style="flex:1;min-width:0" readonly value={viewLink} aria-label="Link da ficha" /><button class="btn sm" onclick={() => copy(viewLink)}><Icon name="copy" />Copiar</button></div>{/if}
		{/if}
		{#if det.body}
			<article class="doc">{det.body}</article>
		{:else if f.status === 'signed' && !f.erased_at}
			<dl class="qa">
				{#each det.lines as l (l.id)}
					{#if l.kind === 'section'}<dt class="sec-t">{l.label}</dt>
					{:else}<dt>{l.label}</dt><dd class:alert={l.alert}>{#if l.alert}<Icon name="alert" /> {/if}{l.answer || 'Sem resposta'}</dd>{/if}
				{/each}
			</dl>
		{:else if f.status === 'pending'}
			<p class="help">{det.lines.filter((l) => l.kind !== 'section').length} perguntas esperando resposta.</p>
		{/if}
		{#if f.signed_at && f.signature_svg}
			<div class="card" style="padding:10px 12px;margin-top:12px">
				<svg class="sig-view" viewBox="0 0 600 200" aria-label="Assinatura"><path d={f.signature_svg} /></svg>
				<p style="margin:4px 0">Assinado por <b>{f.signer_name}</b> em {dateTimeBR(f.signed_at)}{f.ip ? ` · rede ${f.ip}` : ''}.</p>
				<p class="hash">Código do documento: {f.content_hash}</p>
			</div>
		{/if}
		{#if f.status === 'cancelled'}<p class="help">Cancelada: {f.cancel_reason}</p>{/if}
	{/if}
	{#snippet footer()}
		{#if det}
			{#if !det.form.erased_at && det.form.status !== 'cancelled'}<a class="btn" href="/api/client-forms/{det.form.id}/pdf" target="_blank" rel="noopener"><Icon name="down" />PDF</a>{/if}
			{#if det.form.status === 'pending' && canEdit}
				<button class="btn" onclick={() => resend(false)} disabled={form.busy}>Abrir no tablet</button>
				{#if hasPhone}<button class="btn" onclick={() => resend(true)} disabled={form.busy}><Icon name="msg" />Reenviar</button>{/if}
				<button class="btn danger" onclick={cancel} disabled={form.busy}>Cancelar</button>
			{/if}
		{/if}
	{/snippet}
</Inspector>

<style>
	.alerts { display: flex; gap: 10px; padding: 12px 14px; margin-bottom: 12px; border-left: 3px solid var(--danger); }
	.alerts :global(svg) { color: var(--danger); flex: none; margin-top: 2px; }
	.alerts ul { margin: 4px 0 0; padding-left: 18px; }
	.row-btn { all: unset; box-sizing: border-box; display: flex; gap: 10px; align-items: center; width: 100%; cursor: pointer; }
	.row-btn:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
	.row-btn small { display: block; color: var(--text2); }
	.doc { white-space: pre-wrap; font-size: 13px; line-height: 1.6; padding: 12px; border: 1px solid var(--sep); border-radius: 10px; }
	.qa { margin: 0; display: grid; gap: 2px; }
	.qa dt { font-size: 12px; color: var(--text2); margin-top: 8px; }
	.qa dt.sec-t { font-size: 14px; font-weight: 600; color: var(--text); margin-top: 14px; }
	.qa dd { margin: 0; font-weight: 500; }
	.qa dd.alert { color: var(--danger); }
	.qa dd :global(svg) { width: 14px; height: 14px; vertical-align: -2px; margin-right: 4px; }
</style>
