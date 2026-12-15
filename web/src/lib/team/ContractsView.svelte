<script lang="ts">
	// Contratos de parceria (CO-09, Lei 13.352/2016): rascunho com os dados do
	// salão e da profissional, prévia do texto com as cláusulas que a lei exige,
	// envio por WhatsApp para assinatura, encerramento e renovação. O texto
	// enviado fica congelado: só muda criando um novo contrato.
	import { get, post, put } from '#lib/api/client.ts';
	import type { ContractData, ContractDetail, ContractState, PartnerContract, Professional } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { dateBR, dateTimeBR, isoDate, pct } from '#lib/format.ts';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import SignaturePad from '#lib/commissions/SignaturePad.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	let { pros }: { pros: Professional[] } = $props();

	let list = $state<PartnerContract[] | null>(null);
	let failed = $state(false);
	const canEdit = $derived(session.can('team', 'edit'));
	const canEnd = $derived(session.can('team', 'delete'));
	const form = new FormState();

	async function load() {
		try {
			list = await get<PartnerContract[]>('/partner-contracts');
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		load();
	});

	const STATE: Record<ContractState, [string, string]> = {
		draft: ['Rascunho', 'var(--st-fat)'],
		sent: ['Aguardando assinatura', 'var(--st-agu)'],
		scheduled: ['Assinado, começa depois', 'var(--accent)'],
		active: ['Em vigor', 'var(--st-conf)'],
		expiring: ['Vence em breve', 'var(--st-agu)'],
		expired: ['Vencido', 'var(--st-canc)'],
		terminated: ['Encerrado', 'var(--st-fat)']
	};
	const expiring = $derived((list ?? []).filter((c) => c.state === 'expiring' && !c.renewed_by));

	// ---- inspetor ----
	type Mode = 'view' | 'edit' | 'end' | 'sign';
	let open = $state(false);
	let mode = $state<Mode>('view');
	let tab = $state<'dados' | 'texto'>('dados');
	let det = $state<ContractDetail | null>(null);
	let proId = $state('');
	let d = $state<ContractData | null>(null);
	let link = $state('');
	let end = $state({ on: '', reason: '' });
	let sig = $state({ name: '', signature: '' });
	const c = $derived(det?.contract ?? null);
	const partners = $derived(pros.filter((p) => p.active));

	async function openNew() {
		det = null;
		d = null;
		proId = '';
		link = '';
		mode = 'edit';
		tab = 'dados';
		open = true;
	}
	async function pickPro() {
		if (!proId) return;
		try {
			d = await get<ContractData>(`/partner-contracts/suggest?professional_id=${proId}`);
		} catch (e) {
			toasts.error(e);
		}
	}
	async function openOne(x: PartnerContract) {
		link = '';
		try {
			det = await get<ContractDetail>(`/partner-contracts/${x.id}`);
			d = structuredClone($state.snapshot(det.contract.data));
			proId = det.contract.professional_id;
			mode = 'view';
			tab = det.contract.status === 'draft' ? 'dados' : 'texto';
			open = true;
		} catch (e) {
			toasts.error(e);
		}
	}
	async function refresh(id: string) {
		det = await get<ContractDetail>(`/partner-contracts/${id}`);
		d = structuredClone($state.snapshot(det.contract.data));
		load();
	}
	async function save(e: Event) {
		e.preventDefault();
		if (!d) return;
		const body = $state.snapshot(d);
		const r = c
			? await form.run(() => put<PartnerContract>(`/partner-contracts/${c!.id}`, { data: body, version: c!.version }), 'Rascunho salvo')
			: await form.run(() => post<PartnerContract>('/partner-contracts', { professional_id: proId, data: body }), 'Rascunho criado');
		if (r) {
			await refresh(r.id);
			mode = 'view';
			tab = 'texto';
		}
	}
	async function send() {
		if (!c) return;
		if (!(await dialog.confirm(`Enviar o contrato para ${c.professional_name} assinar?`, 'Depois de enviado, o texto não muda mais. Para corrigir, encerre e crie outro.', 'Enviar', false))) return;
		const r = await form.run(() => post<{ url: string; queued: boolean }>(`/partner-contracts/${c!.id}/send`, {}));
		if (r) {
			link = r.url;
			toasts.show(r.queued ? 'Contrato enviado pelo WhatsApp' : 'Contrato pronto. Copie o link para enviar');
			await refresh(c.id);
		}
	}
	async function newLink() {
		if (!c) return;
		const r = await form.run(() => post<{ url: string; queued: boolean }>(`/partner-contracts/${c!.id}/link`, {}));
		if (r) {
			link = r.url;
			toasts.show(r.queued ? 'Link reenviado pelo WhatsApp' : 'Novo link gerado');
		}
	}
	async function copy() {
		await navigator.clipboard?.writeText(link).catch(() => {});
		toasts.show('Link copiado');
	}
	function startEnd() {
		end = { on: isoDate(new Date(Date.now() + (c?.data.notice_days ?? 30) * 86400000)), reason: '' };
		mode = 'end';
	}
	async function terminate(e: Event) {
		e.preventDefault();
		if (!c) return;
		const r = await form.run(() => post<PartnerContract>(`/partner-contracts/${c!.id}/terminate`, end), 'Contrato encerrado');
		if (r) {
			await refresh(c.id);
			mode = 'view';
		}
	}
	async function renew() {
		if (!c) return;
		const r = await form.run(() => post<PartnerContract>(`/partner-contracts/${c!.id}/renew`, {}), 'Renovação criada como rascunho');
		if (r) {
			await refresh(r.id);
			mode = 'view';
			tab = 'texto';
		}
	}
	async function signHere(e: Event) {
		e.preventDefault();
		if (!c) return;
		const r = await form.run(() => post<PartnerContract>(`/partner-contracts/${c!.id}/sign`, sig), 'Contrato assinado');
		if (r) {
			await refresh(c.id);
			mode = 'view';
		}
	}
	const mine = $derived(!!c && session.me?.professional_id === c.professional_id);
	const share = {
		get v() { return d ? d.salon_share_bp / 100 : 0; },
		set v(x: number) { if (d) d.salon_share_bp = Math.round(x * 100); }
	};
</script>

{#if canEdit}
	<div class="fin-bar">
		<span class="help grow">Profissional parceira (Lei 13.352/2016) recebe cota-parte, sem vínculo de emprego. O contrato precisa ser por escrito e homologado no sindicato.</span>
		<button class="btn pri" onclick={openNew}><Icon name="plus" />Novo contrato</button>
	</div>
{/if}

{#if expiring.length && canEdit}
	<div class="banner warn" role="status">
		{expiring.length === 1 ? `O contrato de ${expiring[0]?.professional_name} vence` : `${expiring.length} contratos vencem`} nos próximos 30 dias. Abra para renovar.
	</div>
{/if}

{#if failed}
	<Empty text="Não foi possível carregar os contratos. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !list}
	<div class="skeleton" style="height:160px"></div>
{:else if !list.length}
	<Empty text={canEdit ? 'Nenhum contrato de parceria ainda. Monte o primeiro: os dados do salão já vêm preenchidos e o texto segue a lei.' : 'Você ainda não tem contrato de parceria no sistema.'}>
		{#if canEdit}<button class="btn pri" onclick={openNew}><Icon name="plus" />Novo contrato</button>{/if}
	</Empty>
{:else}
	<table class="tbl">
		<thead><tr><th>Nº</th><th>Profissional</th><th>Vigência</th><th class="num">Cota do salão</th><th>Situação</th></tr></thead>
		<tbody>
			{#each list as x (x.id)}
				<tr onclick={() => openOne(x)} aria-selected={open && c?.id === x.id}>
					<td class="num">{x.number}</td>
					<td><b>{x.professional_name}</b>{#if x.renewed_from}<div class="sec">Renovação</div>{/if}</td>
					<td class="sec">{dateBR(x.starts_on)} a {x.terminated_on ? dateBR(x.terminated_on) : x.ends_on ? dateBR(x.ends_on) : 'prazo indeterminado'}</td>
					<td class="num">{pct(x.salon_share_bp)}</td>
					<td><span class="tag"><i style="background:{STATE[x.state][1]}"></i>{STATE[x.state][0]}</span>{#if x.renewed_by}<div class="sec">Já renovado</div>{/if}</td>
				</tr>
			{/each}
		</tbody>
	</table>
{/if}

<Inspector bind:open title={c ? `Contrato nº ${c.number}` : 'Novo contrato de parceria'} subtitle={c ? `${c.professional_name} · ${STATE[c.state][0]}` : 'Rascunho'} onclose={() => (mode = 'view')}>
	{#snippet tabs()}
		{#if c && mode === 'view'}<Seg label="Seções" bind:value={tab} options={[['dados', 'Situação'], ['texto', 'Texto do contrato']]} />{/if}
	{/snippet}

	{#if mode === 'edit'}
		<form id="fCt" class="stack" onsubmit={save}>
			{#if !c}
				<Field label="Profissional" id="ct-p" help="Os dados do salão vêm do cadastro da empresa.">
					<select id="ct-p" class="inp" bind:value={proId} onchange={pickPro}>
						<option value="">Escolha</option>
						{#each partners as p (p.id)}<option value={p.id}>{p.display_name}{p.is_partner ? '' : ' (ainda não é parceira)'}</option>{/each}
					</select>
				</Field>
			{/if}
			{#if d}
				<p class="help" style="margin:0">Salão: <b>{d.salon_name || 'sem nome'}</b>{d.salon_document ? `, ${d.salon_document}` : ''}. {d.salon_address || 'Endereço não cadastrado.'} <a href="/ajustes/empresa">Corrigir no cadastro da empresa</a></p>
				<Field label="Nome da profissional" id="ct-pn" error={form.errors.professional_name}><input id="ct-pn" class="inp" maxlength="120" bind:value={d.professional_name} /></Field>
				<div class="grid2">
					<Field label="CPF ou CNPJ" id="ct-pd" error={form.errors.professional_document} help="CNPJ do MEI, se tiver"><input id="ct-pd" class="inp" inputmode="numeric" bind:value={d.professional_document} /></Field>
					<Field label="Cota-parte do salão (%)" id="ct-sh" error={form.errors.salon_share_bp} help="O resto é da profissional"><input id="ct-sh" class="inp" type="number" min="1" max="99" step="0.5" bind:value={share.v} /></Field>
				</div>
				<Field label="Endereço da profissional" id="ct-pa" error={form.errors.professional_address}><input id="ct-pa" class="inp" maxlength="300" bind:value={d.professional_address} /></Field>
				<Field label="Atividades" id="ct-ac" error={form.errors.activities} help="Ex.: cabeleireira, manicure"><input id="ct-ac" class="inp" maxlength="300" bind:value={d.activities} /></Field>
				<div class="grid2">
					<Field label="Início" id="ct-s" error={form.errors.starts_on}><input id="ct-s" class="inp" type="date" bind:value={d.starts_on} /></Field>
					<Field label="Fim" id="ct-e" error={form.errors.ends_on} help="Vazio = prazo indeterminado"><input id="ct-e" class="inp" type="date" bind:value={d.ends_on} /></Field>
				</div>
				<div class="grid2">
					<Field label="Dia do repasse" id="ct-pay" error={form.errors.payment_day} help="1 a 28 de cada mês"><input id="ct-pay" class="inp" type="number" min="1" max="28" bind:value={d.payment_day} /></Field>
					<Field label="Aviso prévio (dias)" id="ct-nd" error={form.errors.notice_days} help="A lei pede no mínimo 30"><input id="ct-nd" class="inp" type="number" min="30" max="180" bind:value={d.notice_days} /></Field>
				</div>
				<Field label="Cláusulas adicionais" id="ct-x" error={form.errors.extra_clauses} help="Opcional. Entram depois das cláusulas da lei."><textarea id="ct-x" class="inp" rows="4" maxlength="4000" bind:value={d.extra_clauses}></textarea></Field>
			{/if}
		</form>
	{:else if mode === 'end' && c}
		<form id="fEnd" class="stack" onsubmit={terminate}>
			<p class="help" style="margin:0">O contrato prevê {c.data.notice_days} dias de aviso. A profissional deixa de ser parceira no último dia e passa a comissão comum.</p>
			<Field label="Último dia da parceria" id="te-on" error={form.errors.on}><input id="te-on" class="inp" type="date" bind:value={end.on} /></Field>
			<Field label="Motivo" id="te-r" error={form.errors.reason} help="Fica no histórico do contrato"><textarea id="te-r" class="inp" rows="3" maxlength="300" bind:value={end.reason}></textarea></Field>
		</form>
	{:else if mode === 'sign' && c}
		<form id="fSig" class="stack" onsubmit={signHere}>
			<p class="help" style="margin:0">Leia o texto na aba ao lado antes de assinar.</p>
			<Field label="Seu nome completo" id="sg-n" error={form.errors.name}><input id="sg-n" class="inp" bind:value={sig.name} autocomplete="name" /></Field>
			<SignaturePad bind:value={sig.signature} disabled={form.busy} />
		</form>
	{:else if c && det}
		{#if tab === 'texto'}
			{#if det.problem}<div class="banner warn" role="status">Falta para enviar: {det.problem.message}</div>{/if}
			{#if c.status === 'draft'}<p class="help">Prévia. O texto final é gerado no envio.</p>{/if}
			<article class="ct-body">{det.body}</article>
			{#if c.body_hash}<p class="hash">Código do documento: {c.body_hash}</p>{/if}
		{:else}
			<div class="list">
				<div class="li"><span class="grow">Vigência</span><span class="v">{dateBR(c.starts_on)} a {c.ends_on ? dateBR(c.ends_on) : 'indeterminado'}</span></div>
				<div class="li"><span class="grow">Cota-parte do salão</span><span class="v">{pct(c.salon_share_bp)}</span></div>
				<div class="li"><span class="grow">Repasse</span><span class="v">todo dia {c.data.payment_day}</span></div>
				<div class="li"><span class="grow">Aviso prévio</span><span class="v">{c.data.notice_days} dias</span></div>
				{#if c.sent_at}<div class="li"><span class="grow">Enviado<small>{c.sent_by_name ?? ''}</small></span><span class="v">{dateTimeBR(c.sent_at)}</span></div>{/if}
				{#if c.signed_at}<div class="li"><span class="grow">Assinado<small>{c.signer_name}{c.ip ? ` · rede ${c.ip}` : ''}</small></span><span class="v">{dateTimeBR(c.signed_at)}</span></div>{/if}
				{#if c.terminated_at}<div class="li"><span class="grow">Encerrado<small>{c.termination_reason}</small></span><span class="v">último dia {dateBR(c.terminated_on)}</span></div>{/if}
			</div>
			{#if c.signature_svg}<svg class="sig-view" viewBox="0 0 600 200" aria-label="Assinatura"><path d={c.signature_svg} /></svg>{/if}
			{#if det.problem && c.status === 'draft'}<div class="banner warn" role="status" style="margin-top:12px">Falta para enviar: {det.problem.message}</div>{/if}
			{#if link}
				<div class="card" style="padding:12px;margin-top:12px">
					<p class="help" style="margin:0 0 6px">Link de assinatura, vale por 30 dias:</p>
					<div class="row-flex" style="flex-wrap:nowrap"><input class="inp" style="flex:1;min-width:0" readonly value={link} aria-label="Link de assinatura" /><button class="btn sm" onclick={copy}><Icon name="copy" />Copiar</button></div>
				</div>
			{/if}
			{#if c.status === 'draft'}<p class="help">Rascunho: ainda dá para mudar tudo. Ao enviar, o texto congela.</p>{/if}
			{#if c.status === 'signed'}<p class="help">Leve uma via impressa para homologar no sindicato da categoria. <a href="#imprimir" onclick={(e) => { e.preventDefault(); tab = 'texto'; setTimeout(() => window.print(), 50); }}>Imprimir</a></p>{/if}
		{/if}
	{/if}

	{#snippet footer()}
		{#if mode === 'edit'}
			{#if c}<button class="btn" onclick={() => (mode = 'view')}>Cancelar</button>{/if}
			<button class="btn pri" type="submit" form="fCt" disabled={form.busy || !d}>Salvar rascunho</button>
		{:else if mode === 'end'}
			<button class="btn" onclick={() => (mode = 'view')}>Voltar</button>
			<button class="btn danger" type="submit" form="fEnd" disabled={form.busy}>Encerrar contrato</button>
		{:else if mode === 'sign'}
			<button class="btn" onclick={() => (mode = 'view')}>Voltar</button>
			<button class="btn pri" type="submit" form="fSig" disabled={form.busy || !sig.signature || sig.name.trim().length < 3}>Assinar</button>
		{:else if c}
			{#if c.status === 'draft' && canEdit}
				<button class="btn" onclick={() => { mode = 'edit'; }}>Editar</button>
				<button class="btn pri" onclick={send} disabled={form.busy || !!det?.problem}><Icon name="send" />Enviar</button>
			{/if}
			{#if c.status === 'sent' && canEdit}<button class="btn" onclick={newLink} disabled={form.busy}><Icon name="refresh" />Reenviar link</button>{/if}
			{#if c.status === 'sent' && mine}<button class="btn pri" onclick={() => (mode = 'sign')}>Assinar aqui</button>{/if}
			{#if c.status === 'signed' && c.ends_on && !c.renewed_by && canEdit}<button class="btn" onclick={renew} disabled={form.busy}><Icon name="refresh" />Renovar</button>{/if}
			{#if c.status !== 'terminated' && canEnd && c.state !== 'expired'}<button class="btn danger" onclick={startEnd}>{c.status === 'signed' ? 'Encerrar' : 'Cancelar'}</button>{/if}
		{/if}
	{/snippet}
</Inspector>

<style>
	.ct-body { white-space: pre-wrap; font-size: 13px; line-height: 1.6; padding: 12px; border: 1px solid var(--sep); border-radius: 10px; background: var(--bg2, transparent); }
</style>
