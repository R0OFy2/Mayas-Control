<script lang="ts">
	import { del, get, post, put, qs } from '#lib/api/client.ts';
	import { dateTimeBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';

	type Key = { id: string; name: string; preset: string; hint: string; created_by_name: string | null; last_used_at: string | null; revoked_at: string | null; created_at: string };
	type Endpoint = { id: string; url: string; description: string; events: string[]; active: boolean; disabled_reason: string | null; created_at: string; failures_24h: number; delivered_24h: number };
	type Ev = { event: string; label: string };
	type Exp = { id: string; requested_by_name: string | null; size_bytes: number; tables: number; rows: number; created_at: string };
	type View = { keys: Key[]; endpoints: Endpoint[]; events: Ev[]; exports: Exp[] };
	type Delivery = { id: string; endpoint_id: string; event: string; payload: unknown; status: string; attempts: number; next_attempt_at: string; response_code: number | null; response_ms: number | null; last_error: string | null; delivered_at: string | null; created_at: string };

	let v = $state<View | null>(null);
	let failed = $state(false);
	let deliveries = $state<Delivery[]>([]);
	let dFilter = $state<'' | 'pending' | 'delivered' | 'failed'>('');
	let shown = $state<string | null>(null);
	const form = new FormState();

	async function load() {
		try {
			v = await get<View>('/integrations');
			failed = false;
			await loadDeliveries();
		} catch {
			failed = true;
		}
	}
	async function loadDeliveries() {
		deliveries = await get<Delivery[]>('/integrations/deliveries' + qs({ status: dFilter || null }));
	}
	$effect(() => { load(); });
	let ready = false;
	$effect(() => {
		void dFilter;
		if (ready) loadDeliveries();
		ready = true;
	});

	const PRESETS: [string, string][] = [['read_only', 'Somente leitura'], ['booking', 'Agenda e clientes'], ['full', 'Completo']];
	const PRESET_HELP: Record<string, string> = {
		read_only: 'Lê tudo, não altera nada. Bom para planilhas e painéis.',
		booking: 'Cria e altera agendamentos e clientes; lê catálogo e equipe. Bom para site ou chatbot de agendamento.',
		full: 'Faz o mesmo que a gerência, exceto assinatura e permissões.'
	};
	const presetLabel = (p: string) => PRESETS.find(([k]) => k === p)?.[1] ?? p;
	const evLabel = (e: string) => v?.events.find((x) => x.event === e)?.label ?? e;
	const epUrl = (id: string) => v?.endpoints.find((e) => e.id === id)?.url ?? '';
	const size = (b: number) => (b > 1048576 ? `${(b / 1048576).toLocaleString('pt-BR', { maximumFractionDigits: 1 })} MB` : `${Math.max(1, Math.round(b / 1024))} KB`);
	const STATUS: Record<string, [string, string]> = { pending: ['Na fila', 'var(--st-agu)'], delivered: ['Entregue', 'var(--st-conf)'], failed: ['Falhou', 'var(--st-canc)'] };

	// ---- chaves
	let keyOpen = $state(false);
	let keyName = $state('');
	let keyPreset = $state('read_only');
	let newToken = $state<string | null>(null);
	function openKey() { keyName = ''; keyPreset = 'read_only'; newToken = null; keyOpen = true; }
	async function createKey(e: Event) {
		e.preventDefault();
		const r = await form.run(() => post<{ key: Key; token: string }>('/integrations/keys', { name: keyName, preset: keyPreset }), 'Chave criada');
		if (r) { newToken = r.token; await load(); }
	}
	async function revoke(k: Key) {
		if (!(await dialog.confirm(`Revogar a chave “${k.name}”?`, 'As integrações que usam esta chave param na hora. Não dá para desfazer.', 'Revogar'))) return;
		const r = await form.run(() => del<View>(`/integrations/keys/${k.id}`), 'Chave revogada');
		if (r) v = r;
	}
	async function copy(t: string, what = 'Copiado') {
		await navigator.clipboard.writeText(t);
		toasts.show(what);
	}

	// ---- webhooks
	let epOpen = $state(false);
	let editing = $state<Endpoint | null>(null);
	let epUrlIn = $state('');
	let epDesc = $state('');
	let epEvents = $state<string[]>([]);
	let epActive = $state(true);
	let secret = $state<string | null>(null);
	function openEp(e: Endpoint | null) {
		editing = e;
		epUrlIn = e?.url ?? 'https://';
		epDesc = e?.description ?? '';
		epEvents = e ? [...e.events] : [];
		epActive = e?.active ?? true;
		secret = null;
		epOpen = true;
	}
	function toggleEv(ev: string) {
		epEvents = epEvents.includes(ev) ? epEvents.filter((x) => x !== ev) : [...epEvents, ev];
	}
	const groups = $derived.by(() => {
		const g: Record<string, Ev[]> = {};
		const names: Record<string, string> = { appointment: 'Agenda', client: 'Clientes', order: 'Comandas', finance: 'Financeiro', package: 'Pacotes', review: 'Avaliações', professional: 'Equipe' };
		for (const e of v?.events ?? []) (g[names[e.event.split('.')[0] ?? ''] ?? 'Outros'] ??= []).push(e);
		return Object.entries(g);
	});
	async function saveEp(e: Event) {
		e.preventDefault();
		const body = { url: epUrlIn, description: epDesc, events: epEvents, active: epActive };
		if (editing) {
			const r = await form.run(() => put<Endpoint>(`/integrations/webhooks/${editing!.id}`, body), 'Webhook salvo');
			if (r) { epOpen = false; await load(); }
		} else {
			const r = await form.run(() => post<{ endpoint: Endpoint; secret: string }>('/integrations/webhooks', body), 'Webhook criado');
			if (r) { secret = r.secret; editing = r.endpoint; await load(); }
		}
	}
	async function reveal(ep: Endpoint) {
		const r = await form.run(() => get<{ secret: string }>(`/integrations/webhooks/${ep.id}/secret`));
		if (r) secret = r.secret;
	}
	async function rotate(ep: Endpoint) {
		if (!(await dialog.confirm('Trocar o segredo?', 'O segredo atual deixa de valer na hora. Atualize o sistema que recebe os eventos logo em seguida.', 'Trocar segredo'))) return;
		const r = await form.run(() => post<{ secret: string }>(`/integrations/webhooks/${ep.id}/secret`), 'Segredo trocado');
		if (r) secret = r.secret;
	}
	async function removeEp(ep: Endpoint) {
		if (!(await dialog.confirm('Excluir este webhook?', `${ep.url} para de receber eventos e o histórico de entregas dele é apagado.`, 'Excluir'))) return;
		await form.run(() => del(`/integrations/webhooks/${ep.id}`), 'Webhook excluído');
		epOpen = false;
		await load();
	}
	async function test(ep: Endpoint) {
		const r = await form.run(() => post<Delivery>(`/integrations/webhooks/${ep.id}/test`));
		if (r) {
			if (r.status === 'delivered') toasts.show(`Teste entregue: ${ep.url} respondeu ${r.response_code}`);
			else toasts.error(`Teste não entregue: ${r.last_error ?? 'sem resposta'}`);
			await load();
		}
	}
	async function retry(d: Delivery) {
		await form.run(() => post(`/integrations/deliveries/${d.id}/retry`), 'Entrega volta para a fila agora');
		await loadDeliveries();
	}

	// ---- exportação
	let exporting = $state(false);
	async function exportAll() {
		exporting = true;
		try {
			const r = await fetch('/api/integrations/export', { method: 'POST' });
			if (!r.ok) throw new Error();
			const blob = await r.blob();
			const name = /filename="([^"]+)"/.exec(r.headers.get('content-disposition') ?? '')?.[1] ?? 'mayas.zip';
			const a = document.createElement('a');
			a.href = URL.createObjectURL(blob);
			a.download = name;
			a.click();
			URL.revokeObjectURL(a.href);
			toasts.show('Exportação baixada');
			await load();
		} catch {
			toasts.error('Não foi possível gerar a exportação. Tente de novo.');
		} finally {
			exporting = false;
		}
	}
</script>

<Page title="Integrações e dados" subtitle="API, webhooks e exportação completa">
	<div class="settings-list">
		{#if failed}
			<Empty text="Não foi possível carregar as integrações. Verifique a conexão.">
				<button class="btn" onclick={load}>Tentar de novo</button>
			</Empty>
		{:else if !v}
			<div class="card skeleton" style="height:160px"></div>
			<div class="card skeleton" style="height:200px"></div>
		{:else}
			<section aria-labelledby="k-t">
				<div class="row-flex sec-h">
					<div class="hl" id="k-t">Chaves de API</div>
					<a class="lnk" href="/desenvolvedores" target="_blank" rel="noopener">Documentação da API <Icon name="link" /></a>
				</div>
				{#if v.keys.length === 0}
					<Empty text="Nenhuma chave ainda. Crie uma para ligar o Mayas Control a outro sistema, como seu site, uma planilha ou o seu contador.">
						<button class="btn pri" onclick={openKey}><Icon name="plus" />Nova chave</button>
					</Empty>
				{:else}
					<div class="list card">
						{#each v.keys as k (k.id)}
							<div class="li" class:off={k.revoked_at}>
								<div class="grow">
									<div>{k.name} <span class="tag">{presetLabel(k.preset)}</span>{#if k.revoked_at}<span class="tag"><i style="background:var(--st-fat)"></i>Revogada</span>{/if}</div>
									<div class="cap"><code>{k.hint}…</code> · criada por {k.created_by_name ?? '—'} em {dateTimeBR(k.created_at)} · {k.last_used_at ? `usada ${dateTimeBR(k.last_used_at)}` : 'nunca usada'}</div>
								</div>
								{#if !k.revoked_at}<button class="btn danger" onclick={() => revoke(k)} disabled={form.busy}>Revogar</button>{/if}
							</div>
						{/each}
					</div>
					<div style="margin-top:10px"><button class="btn" onclick={openKey}><Icon name="plus" />Nova chave</button></div>
				{/if}
			</section>

			<section aria-labelledby="w-t">
				<div class="row-flex sec-h"><div class="hl" id="w-t">Webhooks</div></div>
				{#if v.endpoints.length === 0}
					<Empty text="Nenhum webhook. Com eles, outro sistema fica sabendo na hora quando alguém agenda, uma comanda é faturada ou uma cliente é cadastrada.">
						<button class="btn pri" onclick={() => openEp(null)}><Icon name="plus" />Novo webhook</button>
					</Empty>
				{:else}
					<div class="list card">
						{#each v.endpoints as ep (ep.id)}
							<button class="li" onclick={() => openEp(ep)}>
								<span class="tag"><i style="background:{ep.active ? 'var(--st-conf)' : 'var(--st-fat)'}"></i>{ep.active ? 'Ligado' : 'Desligado'}</span>
								<div class="grow" style="min-width:0;text-align:left">
									<div class="ell">{ep.url}</div>
									<div class="cap">{ep.description || `${ep.events.length} ${ep.events.length === 1 ? 'evento' : 'eventos'}`} · 24 h: {ep.delivered_24h} entregues{ep.failures_24h ? `, ${ep.failures_24h} com falha` : ''}</div>
									{#if ep.disabled_reason}<div class="cap" style="color:var(--danger)">{ep.disabled_reason}</div>{/if}
								</div>
								<Icon name="r" />
							</button>
						{/each}
					</div>
					<div style="margin-top:10px"><button class="btn" onclick={() => openEp(null)}><Icon name="plus" />Novo webhook</button></div>

					<div class="row-flex sec-h" style="margin-top:20px">
						<div class="hl" style="font-size:15px">Entregas recentes</div>
						<Seg label="Situação" bind:value={dFilter} options={[['', 'Todas'], ['delivered', 'Entregues'], ['pending', 'Na fila'], ['failed', 'Falharam']]} />
					</div>
					{#if deliveries.length === 0}
						<Empty text="Nenhuma entrega com esse filtro." />
					{:else}
						<div class="card" style="overflow:auto">
							<table class="tbl">
								<thead><tr><th>Quando</th><th>Evento</th><th>Situação</th><th>Resposta</th><th></th></tr></thead>
								<tbody>
									{#each deliveries as d (d.id)}
										{@const st = STATUS[d.status] ?? ['', '']}
										<tr style="cursor:default">
											<td>{dateTimeBR(d.created_at)}<div class="cap ell" style="max-width:200px">{epUrl(d.endpoint_id)}</div></td>
											<td>{d.event === 'ping' ? 'Teste' : evLabel(d.event)}<div class="cap"><code>{d.event}</code></div></td>
											<td><span class="tag"><i style="background:{st[1]}"></i>{st[0]}</span><div class="cap">{d.attempts} {d.attempts === 1 ? 'tentativa' : 'tentativas'}{d.status === 'pending' && d.attempts ? ` · próxima ${dateTimeBR(d.next_attempt_at)}` : ''}</div></td>
											<td>{d.response_code ?? '—'}{#if d.response_ms !== null}<span class="cap"> · {d.response_ms} ms</span>{/if}{#if d.last_error && d.status !== 'delivered'}<div class="cap">{d.last_error}</div>{/if}</td>
											<td class="num" style="white-space:nowrap">
												<button class="btn ghost" onclick={() => (shown = shown === d.id ? null : d.id)} aria-expanded={shown === d.id}>Ver dados</button>
												{#if d.status !== 'pending'}<button class="btn ghost" onclick={() => retry(d)} disabled={form.busy}>Reenviar</button>{/if}
											</td>
										</tr>
										{#if shown === d.id}<tr><td colspan="5"><pre class="payload">{JSON.stringify(d.payload, null, 2)}</pre></td></tr>{/if}
									{/each}
								</tbody>
							</table>
						</div>
					{/if}
				{/if}
			</section>

			<section class="card" style="padding:20px;display:grid;gap:12px" aria-labelledby="e-t">
				<div class="hl" id="e-t">Exportar todos os dados</div>
				<p class="sub">Um arquivo .zip com uma planilha por tabela: clientes, agenda, comandas, financeiro, estoque, comissões e o resto. Abre no Excel. Os dados são seus e podem sair quando você quiser.</p>
				<div><button class="btn pri" onclick={exportAll} disabled={exporting}><Icon name="down" />{exporting ? 'Gerando…' : 'Baixar exportação completa'}</button></div>
				{#if v.exports.length}
					<div class="cap">Últimas: {#each v.exports.slice(0, 3) as x, i (x.id)}{i ? ' · ' : ''}{dateTimeBR(x.created_at)} por {x.requested_by_name ?? '—'} ({x.rows.toLocaleString('pt-BR')} linhas, {size(x.size_bytes)}){/each}</div>
				{/if}
			</section>

			<p class="help-box">Só o proprietário vê esta tela. Toda ação feita por uma chave fica na auditoria com o nome da chave. Os eventos chegam assinados com o cabeçalho <code>Mayas-Signature</code>; veja na documentação como conferir.</p>
		{/if}
	</div>
</Page>

<Inspector bind:open={keyOpen} title="Nova chave de API">
	{#if newToken}
		<div style="display:grid;gap:12px">
			<div class="banner warn" role="status">Copie a chave agora. Por segurança ela não aparece de novo.</div>
			<div class="secret"><code>{newToken}</code><button class="btn icon" onclick={() => copy(newToken ?? '', 'Chave copiada')} aria-label="Copiar chave"><Icon name="copy" /></button></div>
			<p class="help">Use no cabeçalho <code>Authorization: Bearer {newToken.slice(0, 9)}…</code> de cada requisição.</p>
			<div><button class="btn pri" onclick={() => (keyOpen = false)}>Pronto, copiei</button></div>
		</div>
	{:else}
		<form id="key-f" style="display:grid;gap:14px" onsubmit={createKey}>
			<Field label="Nome" id="k_name" error={form.errors.name} help="Para lembrar onde a chave é usada. Ex.: Site do salão."><input class="inp" id="k_name" maxlength="80" required bind:value={keyName} /></Field>
			<Field label="O que a chave pode fazer" id="k_preset" error={form.errors.preset}>
				<Seg label="Permissão" bind:value={keyPreset} options={PRESETS} />
			</Field>
			<p class="help">{PRESET_HELP[keyPreset]}</p>
		</form>
	{/if}
	{#snippet footer()}
		{#if !newToken}<button class="btn pri" form="key-f" disabled={form.busy}>Criar chave</button>{/if}
	{/snippet}
</Inspector>

<Inspector bind:open={epOpen} title={editing ? 'Webhook' : 'Novo webhook'} subtitle={editing?.url ?? ''}>
	<div style="display:grid;gap:14px">
		{#if secret}
			<div style="display:grid;gap:8px">
				<div class="cap">Segredo de assinatura</div>
				<div class="secret"><code>{secret}</code><button class="btn icon" onclick={() => copy(secret ?? '', 'Segredo copiado')} aria-label="Copiar segredo"><Icon name="copy" /></button></div>
				<p class="help">Guarde no sistema que recebe os eventos para conferir o cabeçalho <code>Mayas-Signature</code>.</p>
			</div>
		{/if}
		<form id="ep-f" style="display:grid;gap:14px" onsubmit={saveEp}>
			<Field label="Endereço que recebe os eventos" id="ep_url" error={form.errors.url} help="Precisa começar com https://"><input class="inp" id="ep_url" type="url" required bind:value={epUrlIn} /></Field>
			<Field label="Descrição" id="ep_desc" error={form.errors.description}><input class="inp" id="ep_desc" maxlength="120" placeholder="Ex.: CRM, planilha de vendas" bind:value={epDesc} /></Field>
			<fieldset class="evs">
				<legend class="cap">Eventos {#if form.errors.events}<span style="color:var(--danger)">· {form.errors.events}</span>{/if}</legend>
				{#each groups as [g, evs] (g)}
					<div class="ev-g">
						<div class="lh">{g}</div>
						{#each evs as ev (ev.event)}
							<label class="check"><input type="checkbox" checked={epEvents.includes(ev.event)} onchange={() => toggleEv(ev.event)} /> {ev.label}</label>
						{/each}
					</div>
				{/each}
			</fieldset>
			{#if editing}
				<label class="sw-row"><input type="checkbox" class="sw" bind:checked={epActive} /> Ligado</label>
			{/if}
		</form>
		{#if editing}
			<div class="row-flex" style="gap:8px;flex-wrap:wrap">
				<button class="btn" onclick={() => test(editing!)} disabled={form.busy || !editing.active}><Icon name="send" />Enviar teste</button>
				{#if !secret}<button class="btn" onclick={() => reveal(editing!)} disabled={form.busy}><Icon name="eye" />Ver segredo</button>{/if}
				<button class="btn" onclick={() => rotate(editing!)} disabled={form.busy}><Icon name="refresh" />Trocar segredo</button>
				<button class="btn danger" onclick={() => removeEp(editing!)} disabled={form.busy}><Icon name="trash" />Excluir</button>
			</div>
		{/if}
	</div>
	{#snippet footer()}
		<button class="btn pri" form="ep-f" disabled={form.busy}>{editing ? 'Salvar' : 'Criar webhook'}</button>
	{/snippet}
</Inspector>

<style>
	.sec-h { justify-content: space-between; align-items: center; margin-bottom: 10px; gap: 12px; flex-wrap: wrap; }
	.sec-h .lnk { display: inline-flex; gap: 4px; align-items: center; }
	.li.off { opacity: 0.6; }
	button.li { width: 100%; border: 0; background: none; font: inherit; color: inherit; cursor: pointer; }
	.ell { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.sub { color: var(--text2); font-size: 14px; }
	.secret { display: flex; gap: 8px; align-items: center; }
	.secret code { flex: 1; min-width: 0; overflow-wrap: anywhere; background: var(--fill); padding: 10px 12px; border-radius: var(--r-ctl); font-size: 13px; }
	.payload { margin: 0; max-height: 260px; overflow: auto; background: var(--fill); padding: 12px; border-radius: var(--r-ctl); font-size: 12px; }
	.evs { border: 0; padding: 0; margin: 0; display: grid; gap: 10px; }
	.ev-g { display: grid; gap: 6px; }
	code { font-size: 12px; }
</style>
