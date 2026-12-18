<script lang="ts">
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { get, post, put, del, api, ApiError } from '#lib/api/client.ts';
	import type { ClientDetail, ClientPackage, Note, Sheet, LedgerRow, FileRow, Balances } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { brl, dateBR, dateTimeBR, initials, parseMoney, pct, phoneBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import ClientForm, { draftFrom, toBody, blankClient } from '#lib/clients/ClientForm.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';
	import GalleryTab from '#lib/clients/GalleryTab.svelte';
	import FormsTab from '#lib/clients/FormsTab.svelte';
	import LoyaltyTab from '#lib/clients/LoyaltyTab.svelte';

	type Tab = 'historico' | 'anotacoes' | 'anamnese' | 'fichas' | 'carteira' | 'fidelidade' | 'pacotes' | 'galeria' | 'arquivos' | 'lgpd';
	const id = $derived(page.params.id!);
	let c = $state<ClientDetail | null>(null);
	let missing = $state(false);
	let tab = $state<Tab>('anotacoes');
	let notes = $state<Note[]>([]);
	let sheets = $state<Sheet[]>([]);
	let ledger = $state<LedgerRow[]>([]);
	let files = $state<FileRow[]>([]);
	let pkgs = $state<ClientPackage[] | null>(null);
	const form = new FormState();

	async function load() {
		try {
			c = await get<ClientDetail>(`/clients/${id}`);
			missing = false;
		} catch (e) {
			if (e instanceof ApiError && e.status === 404) missing = true;
			else throw e;
		}
	}
	async function loadTab(t: Tab) {
		if (t === 'anotacoes') notes = await get(`/clients/${id}/notes`);
		if (t === 'fichas') sheets = await get(`/clients/${id}/sheets`);
		if (t === 'carteira') ledger = await get(`/clients/${id}/ledger`);
		if (t === 'arquivos') files = await get(`/clients/${id}/files`);
		if (t === 'pacotes') pkgs = await get<ClientPackage[]>(`/packages?client_id=${id}`).catch(() => []);
	}
	// Alertas das anamneses assinadas, visíveis em qualquer aba.
	let alerts = $state<string[]>([]);
	async function loadAlerts() {
		alerts = (await get<{ alerts: string[] }>(`/clients/${id}/forms`).catch(() => ({ alerts: [] }))).alerts;
	}
	$effect(() => { void id; load(); loadAlerts(); });
	$effect(() => { void id; loadTab(tab); });

	const canEdit = $derived(session.can('clients', 'edit') && !c?.anonymized_at);
	const special = $derived(session.can('clients', 'special'));
	const m = $derived(c?.metrics);

	// ---- edição ----
	let editOpen = $state(false);
	let f = $state(blankClient());
	function openEdit() {
		if (!c) return;
		f = draftFrom(c);
		editOpen = true;
	}
	async function saveEdit(e: Event) {
		e.preventDefault();
		if (!c) return;
		const r = await form.run(() => put(`/clients/${id}`, { ...toBody(f), version: c!.version }), 'Cadastro salvo');
		if (r) { editOpen = false; await load(); }
	}

	// ---- anotações ----
	let noteText = $state('');
	let notePinned = $state(false);
	async function addNote(e: Event) {
		e.preventDefault();
		const r = await form.run(() => post<Note[]>(`/clients/${id}/notes`, { body: noteText, pinned: notePinned }));
		if (r) { notes = r; noteText = ''; notePinned = false; load(); }
	}
	async function removeNote(n: Note) {
		if (!(await dialog.confirm('Apagar anotação?', n.body.slice(0, 80), 'Apagar'))) return;
		await form.run(() => del(`/clients/${id}/notes/${n.id}`));
		loadTab('anotacoes');
		load();
	}

	// ---- ficha técnica ----
	let sheetOpen = $state(false);
	let sheetEditing = $state<Sheet | null>(null);
	let sf = $state({ title: '', formula: '', notes: '', processing_minutes: null as number | null, applied_on: '', products: [] as { name: string; qty: string }[] });
	function openSheet(s: Sheet | null) {
		sheetEditing = s;
		sf = s
			? { title: s.title, formula: s.formula, notes: s.notes, processing_minutes: s.processing_minutes, applied_on: s.applied_on, products: s.products.map((p) => ({ ...p })) }
			: { title: '', formula: '', notes: '', processing_minutes: null, applied_on: new Date().toISOString().slice(0, 10), products: [{ name: '', qty: '' }] };
		sheetOpen = true;
	}
	async function saveSheet(e: Event) {
		e.preventDefault();
		const body = { ...sf, applied_on: sf.applied_on || null, products: sf.products.filter((p) => p.name.trim()) };
		const r = await form.run(() =>
			sheetEditing ? put<Sheet[]>(`/clients/${id}/sheets/${sheetEditing.id}`, body) : post<Sheet[]>(`/clients/${id}/sheets`, body),
			'Ficha técnica salva'
		);
		if (r) { sheets = r; sheetOpen = false; load(); }
	}

	// ---- carteira ----
	let walletOpen = $state(false);
	let wf = $state({ wallet: 'credit' as 'credit' | 'cashback' | 'debt', direction: 'in' as 'in' | 'out', amount: '', reason: '', expires_on: '' });
	async function saveWallet(e: Event) {
		e.preventDefault();
		const cents = parseMoney(wf.amount);
		if (!cents) { form.errors = { amount_cents: 'Informe o valor.' }; return; }
		const r = await form.run(() => post<Balances>(`/clients/${id}/ledger`, {
			wallet: wf.wallet, amount_cents: wf.direction === 'in' ? cents : -cents, reason: wf.reason,
			expires_on: wf.wallet === 'cashback' && wf.expires_on ? wf.expires_on : null
		}), 'Saldo ajustado');
		if (r) { walletOpen = false; await load(); if (tab === 'carteira') loadTab('carteira'); }
	}
	const WALLET: Record<string, string> = { credit: 'Crédito', cashback: 'Cashback', debt: 'Débito' };

	// ---- arquivos ----
	let upKind = $state('document');
	let upInput = $state<HTMLInputElement>();
	async function upload(e: Event) {
		const file = (e.currentTarget as HTMLInputElement).files?.[0];
		if (!file) return;
		const fd = new FormData();
		fd.append('kind', upKind);
		fd.append('file', file);
		const r = await form.run(() => api<FileRow[]>(`/clients/${id}/files`, { method: 'POST', body: fd }), 'Arquivo enviado');
		if (r) files = r;
		if (upInput) upInput.value = '';
	}
	async function removeFile(fl: FileRow) {
		if (!(await dialog.confirm(`Apagar ${fl.name}?`, 'O arquivo é removido do cadastro.', 'Apagar'))) return;
		await form.run(() => del(`/files/${fl.id}`), 'Arquivo apagado');
		loadTab('arquivos');
	}
	const KIND: Record<string, string> = { document: 'Documento', photo: 'Foto', before: 'Antes', after: 'Depois', signature: 'Assinatura' };
	const UPLOAD_KIND = Object.entries(KIND).filter(([k]) => k !== 'before' && k !== 'after');
	const size = (b: number) => (b > 1e6 ? `${(b / 1e6).toFixed(1)} MB` : `${Math.ceil(b / 1e3)} KB`);

	// ---- LGPD ----
	async function setConsent(purpose: string, granted: boolean) {
		await form.run(() => post(`/clients/${id}/consents`, { purpose, granted }), granted ? 'Consentimento registrado' : 'Consentimento revogado');
		load();
	}
	function exportData() {
		window.location.href = `/api/clients/${id}/export`;
	}
	async function anonymize() {
		if (!(await dialog.confirm('Anonimizar este cliente?', 'Nome, contatos, documentos, anotações e arquivos são apagados para sempre. Os valores financeiros ficam nos relatórios, sem identificação. Não dá para desfazer.', 'Anonimizar'))) return;
		const r = await form.run(() => post(`/clients/${id}/anonymize`), 'Cliente anonimizado');
		if (r !== undefined) load();
	}
	async function remove() {
		if (!c || !(await dialog.confirm(`Excluir ${c.full_name}?`, 'O cadastro sai das listas; o histórico financeiro continua guardado.', 'Excluir'))) return;
		const r = await form.run(() => del(`/clients/${id}`), 'Cliente excluído');
		if (r !== undefined) goto('/clientes');
	}

	const birthdayInfo = $derived.by(() => {
		if (!c?.birthday) return '';
		const [, mo, d] = c.birthday.split('-').map(Number);
		const now = new Date();
		const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
		let next = new Date(now.getFullYear(), mo! - 1, d!);
		if (next < today) next = new Date(now.getFullYear() + 1, mo! - 1, d!);
		const days = Math.round((next.getTime() - today.getTime()) / 864e5);
		const label = `${String(d).padStart(2, '0')}/${String(mo).padStart(2, '0')}`;
		return days === 0 ? `Aniversário hoje (${label})` : days <= 30 ? `Aniversário ${label} · em ${days} dia${days > 1 ? 's' : ''}` : `Aniversário ${label}`;
	});
	const since = $derived(c ? new Date(c.created_at).toLocaleDateString('pt-BR', { month: 'long', year: 'numeric' }) : '');
	const wa = $derived(c?.phone ? `https://wa.me/${c.phone.replace('+', '')}` : '');
	const tabs = $derived<[Tab, string][]>([
		['historico', 'Histórico'], ['anotacoes', 'Anotações'], ['anamnese', 'Anamnese e termos'], ['fichas', 'Ficha técnica'], ['carteira', 'Carteira'], ['fidelidade', 'Fidelidade'], ['pacotes', 'Pacotes'], ['galeria', 'Antes e depois'], ['arquivos', 'Arquivos'], ['lgpd', 'Privacidade']
	]);
</script>

{#if missing}
	<Page title="Cliente"><Empty text="Cliente não encontrado. Ele pode ter sido excluído ou mesclado em outro cadastro."><a class="btn" href="/clientes">Voltar para clientes</a></Empty></Page>
{:else if c}
	<Page title={c.full_name}>
		{#snippet actions()}
			<span class="sp"></span>
			<a class="btn ghost" href="/clientes"><Icon name="l" />Clientes</a>
			{#if wa}<a class="btn" href={wa} target="_blank" rel="noopener"><Icon name="msg" />WhatsApp</a>{/if}
			{#if canEdit}<button class="btn pri" onclick={openEdit}><Icon name="edit" />Editar</button>{/if}
		{/snippet}

		{#if alerts.length && tab !== 'anamnese'}<button class="banner err" style="width:100%;text-align:left;cursor:pointer;border:0;font:inherit" onclick={() => (tab = 'anamnese')}><b>Atenção:</b> {alerts.join(' · ')}</button>{/if}
		{#if c.anonymized_at}<div class="banner" role="status">Cadastro anonimizado em {dateBR(c.anonymized_at)} a pedido do titular.</div>{/if}

		<div class="card cl-head">
			<span class="av lg" aria-hidden="true">{initials(c.full_name)}</span>
			<div class="grow">
				<div class="sec">
					{#if c.phone}<Icon name="phone" /> {phoneBR(c.phone)}{/if}{#if c.phone && c.email} · {/if}{c.email ?? ''}
					{#if !c.phone && !c.email}Sem contato cadastrado{/if}
				</div>
				<div class="tags">
					{#each c.tags as t (t)}<span class="tag">{t}</span>{/each}
					{#if birthdayInfo}<span class="tag"><Icon name="cake" /> {birthdayInfo}</span>{/if}
					{#if c.blocked}<span class="tag"><i style="background:var(--danger)"></i>Agendamento online bloqueado</span>{/if}
					{#if c.default_discount_bp}<span class="tag">Desconto padrão {pct(c.default_discount_bp)}</span>{/if}
					{#if c.rfm}<a class="tag" href="/clientes?segmento={c.rfm.segment}" title={c.rfm.advice}><Icon name="chart" /> {c.rfm.label}</a>{/if}
				</div>
			</div>
			<div class="sec" style="text-align:right">Cliente desde {since}<br>{m?.visits ?? 0} visita{m?.visits === 1 ? '' : 's'}</div>
		</div>

		{#if m}
			<div class="metrics">
				<div class="card met"><span class="cap">Dias sem vir</span><b>{m.days_since_last_visit ?? '—'}</b><span class="d">{m.visits ? `${m.visits} visitas no total` : 'Ainda sem atendimento'}</span></div>
				<div class="card met"><span class="cap">Faturamento</span><b>{brl(m.revenue_cents)}</b><span class="d">Total em comandas pagas</span></div>
				<div class="card met"><span class="cap">Ticket médio</span><b>{brl(m.average_ticket_cents)}</b><span class="d">Por comanda</span></div>
				<div class="card met"><span class="cap">Retorno</span><b>{pct(m.return_rate_bp)}</b><span class="d">Volta em até 60 dias</span></div>
				<div class="card met"><span class="cap">Cancelamentos</span><b>{pct(m.cancellation_rate_bp)}</b><span class="d">Faltas e cancelamentos</span></div>
			</div>
		{/if}

		<div class="cl-grid">
			<div>
				<div style="margin-bottom:14px;overflow-x:auto"><Seg label="Seções do cliente" bind:value={tab} options={tabs} /></div>

				{#if tab === 'historico'}
					<Empty text="O histórico de atendimentos, comandas e pacotes aparece aqui assim que a agenda e as comandas forem usadas." />
				{:else if tab === 'anotacoes'}
					{#if canEdit}
						<form class="card" style="padding:14px;display:grid;gap:10px;margin-bottom:14px" onsubmit={addNote}>
							<label class="sr" for="n_body">Nova anotação</label>
							<textarea class="inp" id="n_body" placeholder="Preferências, alergias, recados para a equipe…" bind:value={noteText} maxlength="5000"></textarea>
							{#if form.errors.body}<span class="err" role="alert">{form.errors.body}</span>{/if}
							<div class="row-flex"><label class="check"><input type="checkbox" bind:checked={notePinned} />Fixar (aparece na agenda e na comanda)</label><span class="sp"></span>
								<button class="btn pri" disabled={!noteText.trim() || form.busy}>Anotar</button></div>
						</form>
					{/if}
					{#if !notes.length}<Empty text="Nenhuma anotação ainda." />{:else}
						<div class="list">
							{#each notes as n (n.id)}
								<div class="li"><div class="grow" style="white-space:pre-wrap">{#if n.pinned}<Icon name="star" /> {/if}{n.body}<small>{n.author_name ?? 'Equipe'} · {dateTimeBR(n.created_at)}</small></div>
									{#if canEdit}<button class="btn icon ghost" aria-label="Apagar anotação" onclick={() => removeNote(n)}><Icon name="trash" /></button>{/if}</div>
							{/each}
						</div>
					{/if}
				{:else if tab === 'fichas'}
					{#if canEdit}<button class="btn" style="margin-bottom:14px" onclick={() => openSheet(null)}><Icon name="plus" />Nova ficha técnica</button>{/if}
					{#if !sheets.length}<Empty text="Registre fórmulas de coloração, produtos e tempos de pausa para repetir o resultado." />{:else}
						<div class="list">
							{#each sheets as s (s.id)}
								<button class="li" style="text-align:left;width:100%;background:none;border:0;cursor:pointer" onclick={() => canEdit && openSheet(s)}>
									<dl class="formula grow" style="margin:4px 0">
										<dt>{s.title} · {dateBR(s.applied_on)}{s.professional_name ? ` com ${s.professional_name}` : ''}</dt>
										{#if s.formula}<dd>{s.formula}</dd>{/if}
										{#if s.products.length}<dd>{s.products.map((p) => `${p.name}${p.qty ? ' ' + p.qty : ''}`).join(' · ')}</dd>{/if}
										{#if s.processing_minutes}<dd>Pausa {s.processing_minutes} min</dd>{/if}
										{#if s.notes}<dd>{s.notes}</dd>{/if}
									</dl>
								</button>
							{/each}
						</div>
					{/if}
				{:else if tab === 'carteira'}
					{#if special && canEdit}<button class="btn" style="margin-bottom:14px" onclick={() => { wf = { wallet: 'credit', direction: 'in', amount: '', reason: '', expires_on: '' }; walletOpen = true; }}><Icon name="wallet" />Ajustar saldo</button>{/if}
					{#if !ledger.length}<Empty text="Sem movimentos. Créditos, cashback e débitos entram aqui pelas comandas ou por ajuste manual." />{:else}
						<table class="tbl">
							<thead><tr><th>Data</th><th>Carteira</th><th>Motivo</th><th class="num">Valor</th></tr></thead>
							<tbody>
								{#each ledger as l (l.id)}
									<tr><td class="sec">{dateTimeBR(l.created_at)}</td><td>{WALLET[l.wallet]}</td>
										<td>{l.reason}{#if l.expires_on}<div class="sec">Vence em {dateBR(l.expires_on)}</div>{/if}</td>
										<td class="num money">{l.amount_cents > 0 ? '+' : '−'} {brl(Math.abs(l.amount_cents))}</td></tr>
								{/each}
							</tbody>
						</table>
					{/if}
				{:else if tab === 'fidelidade'}
					<LoyaltyTab clientId={id} name={c.full_name} phone={c.phone} onchange={load} />
				{:else if tab === 'pacotes'}
					{#if !pkgs}<div class="skeleton" style="height:120px"></div>
					{:else if !pkgs.length}<Empty text="Nenhum pacote. Pacotes vendidos na comanda aparecem aqui com o saldo de sessões." />
					{:else}
						<table class="tbl">
							<thead><tr><th>Pacote</th><th>Sessões</th><th>Vencimento</th><th>Situação</th></tr></thead>
							<tbody>
								{#each pkgs as p (p.id)}
									<tr onclick={() => session.can('packages', 'access') && goto(`/pacotes?visao=vendidos&filtro=&id=${p.id}`)}>
										<td>{p.name}<div class="sec" style="font-size:12px">Vendido em {dateBR(p.sold_on)}{p.order_number ? ` · comanda nº ${p.order_number}` : ''}</div></td>
										<td>{p.sessions - p.used} de {p.sessions} restantes</td>
										<td>{dateBR(p.expires_on)}</td>
										<td>{({ active: p.expiring ? 'Vence em breve' : 'Ativo', exhausted: 'Concluído', expired: 'Vencido', cancelled: 'Cancelado' })[p.status]}</td>
									</tr>
								{/each}
							</tbody>
						</table>
					{/if}
				{:else if tab === 'anamnese'}
					<FormsTab clientId={id} {canEdit} hasPhone={!!c.phone} onchange={loadAlerts} />
				{:else if tab === 'galeria'}
					<GalleryTab clientId={id} {canEdit} hasPhone={!!c.phone} onchange={load} />
				{:else if tab === 'arquivos'}
					{#if canEdit}
						<div class="row-flex" style="margin-bottom:14px;gap:8px">
							<select class="inp" aria-label="Tipo do arquivo" bind:value={upKind} style="max-width:180px">
								{#each UPLOAD_KIND as [k, label] (k)}<option value={k}>{label}</option>{/each}
							</select>
							<button class="btn" onclick={() => upInput?.click()} disabled={form.busy}><Icon name="up" />Enviar arquivo</button>
							<input bind:this={upInput} type="file" hidden accept="image/*,application/pdf,text/plain" onchange={upload} />
						</div>
						<p class="help" style="margin-top:-6px">Imagens, PDF ou texto até 15 MB. Fotos de antes e depois ficam na aba Antes e depois, com o termo de imagem.</p>
					{/if}
					{#if !files.length}<Empty text="Nenhum arquivo. Guarde aqui termos assinados, documentos e fotos de antes e depois." />{:else}
						<div class="files">
							{#each files as fl (fl.id)}
								<div class="card file">
									{#if fl.content_type.startsWith('image/')}<a href="/api/files/{fl.id}" target="_blank" rel="noopener"><img src="/api/files/{fl.id}" alt={fl.name} loading="lazy" /></a>
									{:else}<a class="doc" href="/api/files/{fl.id}" target="_blank" rel="noopener"><Icon name="file" /></a>{/if}
									<div class="row-flex" style="padding:8px 10px;gap:6px"><div class="grow" style="min-width:0"><div class="ell">{fl.name}</div><small class="sec">{KIND[fl.kind] ?? fl.kind} · {size(fl.size_bytes)}</small></div>
										{#if canEdit}<button class="btn icon ghost" aria-label="Apagar {fl.name}" onclick={() => removeFile(fl)}><Icon name="trash" /></button>{/if}</div>
								</div>
							{/each}
						</div>
					{/if}
				{:else if tab === 'lgpd'}
					<div class="lh">Consentimentos</div>
					<div class="list">
						{#each c.consents as cs (cs.purpose)}
							{#if cs.purpose === 'image'}
								<div class="li"><span class="grow">{cs.label}<small>{cs.granted ? 'Termo assinado pela cliente' : 'Exige o termo assinado'}</small></span>
									<button class="btn ghost" onclick={() => (tab = 'galeria')}>{cs.granted ? 'Ver termo' : 'Pedir assinatura'}<Icon name="r" /></button></div>
							{:else}
								<label class="li sw-row"><span class="grow">{cs.label}</span>
									<input type="checkbox" class="sw" checked={cs.granted} disabled={!canEdit} onchange={(e) => setConsent(cs.purpose, e.currentTarget.checked)} /></label>
							{/if}
						{/each}
					</div>
					<p class="help">Cada mudança fica registrada com data e quem registrou. Revogar não apaga o histórico.</p>
					{#if special}
						<div class="lh" style="margin-top:20px">Direitos do titular</div>
						<div class="list">
							<div class="li"><span class="grow">Exportar dados<small>Arquivo com tudo que o salão guarda sobre o cliente</small></span><button class="btn" onclick={exportData}><Icon name="down" />Exportar</button></div>
							{#if !c.anonymized_at}<div class="li"><span class="grow">Anonimizar<small>Apaga dados pessoais e mantém os valores financeiros</small></span><button class="btn danger" onclick={anonymize}>Anonimizar</button></div>{/if}
						</div>
					{/if}
					{#if session.can('clients', 'delete') && !c.anonymized_at}
						<button class="btn danger" style="margin-top:20px" onclick={remove}><Icon name="trash" />Excluir cadastro</button>
					{/if}
				{/if}
			</div>

			<div class="stack">
				<div>
					<div class="lh">Saldo</div>
					<div class="list">
						<div class="li"><div class="grow">Crédito<small>Sinais, trocos e devoluções</small></div><span class="v money">{brl(c.balances.credit_cents)}</span></div>
						<div class="li"><div class="grow">Cashback</div><span class="v money">{brl(c.balances.cashback_cents)}</span></div>
						<div class="li"><div class="grow">Débitos</div><span class="v money" style={c.balances.debt_cents ? 'color:var(--danger)' : ''}>{brl(c.balances.debt_cents)}</span></div>
					</div>
				</div>
				{#if c.rfm}
					<div>
						<div class="lh">Segmento · {c.rfm.label}</div>
						<div class="list">
							<div class="li"><div class="grow">Recência<small>Última compra há {c.rfm.recency_days} dia{c.rfm.recency_days === 1 ? '' : 's'}</small></div><span class="v">{c.rfm.r}/5</span></div>
							<div class="li"><div class="grow">Frequência<small>{c.rfm.frequency} comanda{c.rfm.frequency === 1 ? '' : 's'} em 12 meses</small></div><span class="v">{c.rfm.f}/5</span></div>
							<div class="li"><div class="grow">Valor<small>{brl(c.rfm.monetary_cents)} em 12 meses</small></div><span class="v">{c.rfm.m}/5</span></div>
						</div>
						<p class="help">{c.rfm.advice}</p>
					</div>
				{/if}
				{#if c.guardian || c.dependents.length}
					<div>
						<div class="lh">Família</div>
						<div class="list">
							{#if c.guardian}<a class="li" href="/clientes/{c.guardian.id}"><div class="grow">{c.guardian.full_name}<small>Responsável</small></div><Icon name="r" /></a>{/if}
							{#each c.dependents as d (d.id)}<a class="li" href="/clientes/{d.id}"><div class="grow">{d.full_name}<small>Dependente</small></div><Icon name="r" /></a>{/each}
						</div>
					</div>
				{/if}
				{#if c.last_sheet}
					<div>
						<div class="lh"><Icon name="flask" /> Ficha técnica · {c.last_sheet.title} de {dateBR(c.last_sheet.applied_on)}{c.last_sheet.professional_name ? ` com ${c.last_sheet.professional_name}` : ''}</div>
						<div class="list"><div class="li"><dl class="formula grow" style="margin:6px 0">
							{#if c.last_sheet.formula}<dt>Fórmula</dt><dd>{c.last_sheet.formula}</dd>{/if}
							{#if c.last_sheet.products.length}<dt>Produtos</dt><dd>{c.last_sheet.products.map((p) => `${p.name} ${p.qty}`).join(' · ')}</dd>{/if}
							{#if c.last_sheet.notes}<dt>Atenção</dt><dd>{c.last_sheet.notes}</dd>{/if}
						</dl></div></div>
					</div>
				{/if}
				{#if c.pinned_notes.length || c.notes}
					<div>
						<div class="lh">Anotações</div>
						{#if c.notes}<div class="note" style="margin-bottom:8px">{c.notes}</div>{/if}
						{#each c.pinned_notes as n (n.id)}<div class="note" style="margin-bottom:8px">{n.body}</div>{/each}
					</div>
				{/if}
				{#if c.referred_by}<p class="sec">Indicado por <a href="/clientes/{c.referred_by.id}">{c.referred_by.full_name}</a></p>{/if}
			</div>
		</div>
	</Page>

	<Inspector bind:open={editOpen} title="Editar cliente" subtitle={c.full_name}>
		<ClientForm bind:f {form} id="fCliEdit" onsubmit={saveEdit} />
		{#snippet footer()}<button class="btn pri" type="submit" form="fCliEdit" disabled={form.busy}>{form.busy ? 'Salvando…' : 'Salvar'}</button>{/snippet}
	</Inspector>

	<Inspector bind:open={sheetOpen} title={sheetEditing ? 'Editar ficha técnica' : 'Nova ficha técnica'} subtitle={c.full_name}>
		<form id="fSheet" onsubmit={saveSheet} style="display:grid;gap:14px">
			<Field label="Serviço" id="s_title" error={form.errors.title}><input class="inp" id="s_title" placeholder="Coloração raiz" bind:value={sf.title} /></Field>
			<Field label="Fórmula" id="s_formula"><textarea class="inp" id="s_formula" placeholder="7.1 + 7.11 (1:1) 60 g + OX 20 vol 90 ml" bind:value={sf.formula}></textarea></Field>
			<div class="lh" style="margin:0">Produtos usados</div>
			{#each sf.products as p, i (i)}
				<div class="row-flex" style="gap:8px">
					<input class="inp" aria-label="Produto" placeholder="Produto" bind:value={p.name} />
					<input class="inp" aria-label="Quantidade" placeholder="Qtd." style="max-width:100px" bind:value={p.qty} />
					<button type="button" class="btn icon ghost" aria-label="Remover produto" onclick={() => sf.products.splice(i, 1)}><Icon name="x" /></button>
				</div>
			{/each}
			<button type="button" class="lnk" style="justify-self:start" onclick={() => sf.products.push({ name: '', qty: '' })}>Adicionar produto</button>
			<div class="grid2">
				<Field label="Pausa (min)" id="s_min"><input class="inp" id="s_min" type="number" min="0" bind:value={sf.processing_minutes} /></Field>
				<Field label="Data" id="s_date"><input class="inp" id="s_date" type="date" bind:value={sf.applied_on} /></Field>
			</div>
			<Field label="Atenção / observações" id="s_notes"><textarea class="inp" id="s_notes" bind:value={sf.notes}></textarea></Field>
		</form>
		{#snippet footer()}<button class="btn pri" type="submit" form="fSheet" disabled={form.busy}>Salvar ficha</button>{/snippet}
	</Inspector>

	<Inspector bind:open={walletOpen} title="Ajustar saldo" subtitle={c.full_name}>
		<form id="fWallet" onsubmit={saveWallet} style="display:grid;gap:14px">
			<Seg label="Carteira" bind:value={wf.wallet} options={[['credit', 'Crédito'], ['cashback', 'Cashback'], ['debt', 'Débito']]} />
			<Seg label="Direção" bind:value={wf.direction} options={[['in', wf.wallet === 'debt' ? 'Lançar débito' : 'Adicionar'], ['out', wf.wallet === 'debt' ? 'Quitar' : 'Retirar']]} />
			<Field label="Valor (R$)" id="w_amount" error={form.errors.amount_cents}><input class="inp" id="w_amount" inputmode="decimal" placeholder="0,00" bind:value={wf.amount} /></Field>
			<Field label="Motivo" id="w_reason" error={form.errors.reason} help="Fica no extrato e na auditoria."><input class="inp" id="w_reason" bind:value={wf.reason} /></Field>
			{#if wf.wallet === 'cashback' && wf.direction === 'in'}<Field label="Validade" id="w_exp"><input class="inp" id="w_exp" type="date" bind:value={wf.expires_on} /></Field>{/if}
			{#if form.message}<div class="note" role="alert" style="color:var(--danger)">{form.message}</div>{/if}
		</form>
		{#snippet footer()}<button class="btn pri" type="submit" form="fWallet" disabled={form.busy}>Lançar</button>{/snippet}
	</Inspector>
{/if}

<style>
	.files { display: grid; grid-template-columns: repeat(auto-fill, minmax(160px, 1fr)); gap: 12px; }
	.file { overflow: hidden; }
	.file img { display: block; width: 100%; aspect-ratio: 4/3; object-fit: cover; }
	.file .doc { display: grid; place-items: center; aspect-ratio: 4/3; background: var(--fill2); color: var(--text2); }
	.ell { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 13px; }
</style>
