<script lang="ts">
	// Caixa de entrada compartilhada do WhatsApp (MK-07): a equipe toda vê as
	// conversas, responde dentro da janela de 24 horas, usa respostas rápidas
	// com "/" e passa a conversa para outra pessoa.
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { ApiError, get, post, qs } from '#lib/api/client.ts';
	import type { Client, Conversation, ConversationDetail, InboxList, QuickRendered } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dateTimeBR, initials, phoneBR, timeBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Field from '#lib/ui/Field.svelte';
	import { STATUS_DOT, STATUS_LABEL, kindLabel } from '#lib/marketing/labels.ts';

	let status = $state<'open' | 'closed'>('open');
	let only = $state<'' | 'mine' | 'unassigned' | 'unread'>('');
	let q = $state('');
	let list = $state<InboxList | null>(null);
	let failed = $state(false);
	let selId = $state<string | null>(page.url.searchParams.get('c'));
	let cur = $state<ConversationDetail | null>(null);
	let curFailed = $state(false);

	async function loadList() {
		try {
			list = await get<InboxList>(`/inbox${qs({ status, only: only || null, q: q.trim() || null })}`);
			failed = false;
			if (session.me) session.me.unread_conversations = list.unread;
		} catch {
			failed = true;
		}
	}
	async function loadCur(quiet = false) {
		if (!selId) return (cur = null);
		try {
			const d = await get<ConversationDetail>(`/inbox/${selId}`);
			const grew = !cur || cur.conversation.id !== d.conversation.id || cur.messages.length !== d.messages.length;
			const hadUnread = d.conversation.unread > 0 || (list?.items.find((x) => x.id === d.conversation.id)?.unread ?? 0) > 0;
			cur = d;
			curFailed = false;
			if (hadUnread) loadList();
			if (grew) scrollDown();
		} catch {
			if (!quiet) curFailed = true;
		}
	}
	$effect(() => {
		void status;
		void only;
		const t = setTimeout(loadList, q ? 250 : 0);
		return () => clearTimeout(t);
	});
	$effect(() => {
		void selId;
		cur = null;
		curFailed = false;
		loadCur();
		const u = new URL(page.url.href);
		if (selId) u.searchParams.set('c', selId);
		else u.searchParams.delete('c');
		if (u.search !== page.url.search) goto(u.pathname + u.search, { replace: true, shallow: true });
	});
	// Mensagens novas: confere a cada 10 s.
	$effect(() => {
		const t = setInterval(() => {
			if (document.hidden) return;
			loadList();
			loadCur(true);
		}, 10_000);
		return () => clearInterval(t);
	});

	let thread = $state<HTMLElement>();
	function scrollDown() {
		requestAnimationFrame(() => thread?.scrollTo({ top: thread.scrollHeight }));
	}

	const who = (c: Conversation) => c.client_name || c.contact_name || phoneBR(c.phone);
	function when(iso: string) {
		const d = new Date(iso);
		const today = new Date();
		if (d.toDateString() === today.toDateString()) return timeBR(iso);
		const y = new Date(today.getTime() - 86_400_000);
		if (d.toDateString() === y.toDateString()) return 'Ontem';
		return d.toLocaleDateString('pt-BR', { day: '2-digit', month: '2-digit' });
	}
	function windowText(secs: number) {
		const h = Math.floor(secs / 3600);
		const m = Math.floor((secs % 3600) / 60);
		return h > 0 ? `${h} h ${m} min` : `${m} min`;
	}

	// ---- Resposta ----
	let text = $state('');
	let sending = $state(false);
	let sendErr = $state('');
	let usedQuick = $state<string | null>(null);
	let box = $state<HTMLTextAreaElement>();
	const slash = $derived(text.startsWith('/') && !text.includes(' ') && !text.includes('\n') ? text.slice(1).toLowerCase() : null);
	let quickOpen = $state(false);
	const quickShown = $derived(
		(cur?.quick_replies ?? []).filter((r) => slash === null || r.shortcut.startsWith(slash) || r.title.toLowerCase().includes(slash))
	);
	let quickIx = $state(0);
	$effect(() => {
		void slash;
		quickIx = 0;
	});
	function pick(r: QuickRendered) {
		text = r.text;
		usedQuick = r.id;
		quickOpen = false;
		box?.focus();
	}
	function onKey(e: KeyboardEvent) {
		const menu = (slash !== null || quickOpen) && quickShown.length > 0;
		if (menu && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
			e.preventDefault();
			quickIx = (quickIx + (e.key === 'ArrowDown' ? 1 : quickShown.length - 1)) % quickShown.length;
		} else if (menu && (e.key === 'Enter' || e.key === 'Tab')) {
			e.preventDefault();
			pick(quickShown[quickIx]!);
		} else if (e.key === 'Escape') {
			quickOpen = false;
		} else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
			e.preventDefault();
			send();
		}
	}
	async function send() {
		if (!cur || !text.trim() || sending) return;
		sending = true;
		sendErr = '';
		try {
			cur = await post<ConversationDetail>(`/inbox/${cur.conversation.id}/reply`, { body: text, quick_reply_id: usedQuick });
			text = '';
			usedQuick = null;
			scrollDown();
			loadList();
		} catch (x) {
			sendErr = x instanceof ApiError ? x.message : 'Não foi possível enviar.';
		} finally {
			sending = false;
		}
	}

	async function act(path: string, body: unknown, ok: string) {
		if (!cur) return;
		try {
			cur = await post<ConversationDetail>(`/inbox/${cur.conversation.id}/${path}`, body);
			toasts.show(ok);
			loadList();
		} catch (x) {
			toasts.error(x);
		}
	}

	// ---- Assistente do WhatsApp (MK-12) ----
	async function assistant(paused: boolean) {
		if (!cur) return;
		try {
			await post(`/inbox/${cur.conversation.id}/assistant`, { paused });
			toasts.show(paused ? 'Você assumiu a conversa' : 'Conversa devolvida ao assistente');
			await loadCur();
			loadList();
		} catch (x) {
			toasts.error(x);
		}
	}

	// ---- Ligar a um cadastro ----
	let linkOpen = $state(false);
	let term = $state('');
	let found = $state<Client[]>([]);
	$effect(() => {
		const t0 = term.trim();
		if (t0.length < 2) return void (found = []);
		const t = setTimeout(async () => (found = await get<Client[]>(`/clients${qs({ q: t0, limit: 6 })}`).catch(() => [])), 200);
		return () => clearTimeout(t);
	});
	async function link(c: Client | null) {
		await act('client', { client_id: c?.id ?? null }, c ? `Ligada a ${c.full_name}` : 'Cadastro desligado');
		linkOpen = false;
		term = '';
	}

	// ---- Simulação (sem provedor) ----
	let simOpen = $state(false);
	let sim = $state({ phone: '', name: '', body: '' });
	let simErr = $state<Record<string, string>>({});
	async function simulate() {
		simErr = {};
		try {
			const c = await post<Conversation>('/inbox/simulate', sim);
			simOpen = false;
			sim = { phone: '', name: '', body: '' };
			status = 'open';
			await loadList();
			selId = c.id;
		} catch (x) {
			if (x instanceof ApiError && x.field) simErr = { [x.field]: x.message };
			else toasts.error(x);
		}
	}

	const canReply = $derived(!!list?.can_reply);
	const c = $derived(cur?.conversation);
</script>

<Page title="Conversas" subtitle="WhatsApp do salão">
	{#snippet actions()}
		<Seg label="Situação" bind:value={status} options={[['open', 'Abertas'], ['closed', 'Encerradas']]} />
		<select class="inp" style="width:auto" aria-label="Filtro" bind:value={only}>
			<option value="">Todas</option><option value="mine">Minhas</option><option value="unassigned">Sem responsável</option><option value="unread">Não lidas</option>
		</select>
		<input class="inp cv-search" type="search" placeholder="Buscar nome ou número" aria-label="Buscar conversa" bind:value={q} oninput={() => loadList()} />
		<span class="sp"></span>
		{#if list?.simulated && list.can_manage}
			<button class="btn" onclick={() => ((simOpen = true), (simErr = {}))}><Icon name="msg" /><span class="opt">Simular mensagem</span></button>
		{/if}
		{#if list?.can_manage}<a class="btn" href="/marketing?visao=respostas" aria-label="Respostas e número"><Icon name="gear" /><span class="opt">Respostas e número</span></a>{/if}
	{/snippet}

	{#if failed}
		<Empty text="Não foi possível carregar as conversas."><button class="btn" onclick={loadList}><Icon name="refresh" />Tentar de novo</button></Empty>
	{:else if !list}
		<div class="skeleton" style="height:420px"></div>
	{:else}
		{#if list.simulated}
			<div class="banner warn card cv-ban" role="status"><Icon name="alert" />Nenhum WhatsApp conectado: as respostas ficam como simuladas e nada chega de verdade. Use "Simular mensagem" para testar.</div>
		{:else if !list.phone_number_id}
			<div class="banner card cv-ban" role="status"><Icon name="alert" />Para receber mensagens, informe o id do número do WhatsApp Business em <a href="/marketing?visao=respostas">Respostas e número</a>.</div>
		{/if}
		<div class="cv" class:has-sel={!!selId}>
			<aside class="cv-list card" aria-label="Conversas">
				{#if !list.items.length}
					<div class="cv-empty">
						<Icon name="msg" />
						<p>{q ? 'Nenhuma conversa encontrada.' : status === 'closed' ? 'Nenhuma conversa encerrada.' : only ? 'Nada neste filtro.' : 'Nenhuma conversa ainda. Quando uma cliente mandar mensagem no WhatsApp do salão, ela aparece aqui.'}</p>
					</div>
				{:else}
					{#each list.items as it (it.id)}
						<button class="cv-row" class:sel={it.id === selId} onclick={() => (selId = it.id)} aria-current={it.id === selId ? 'true' : undefined}>
							<span class="av" aria-hidden="true">{initials(who(it))}</span>
							<span class="cv-mid">
								<span class="cv-top"><b class:unread={it.unread > 0}>{who(it)}</b><span class="sec cv-when">{when(it.last_message_at)}</span></span>
								<span class="cv-prev sec">{it.last_preview || ' '}</span>
								<span class="cv-meta">
									{#if !it.client_id}<span class="tag"><i style="background:var(--st-agu)"></i>Sem cadastro</span>{/if}
									{#if it.assigned_name}<span class="sec">Com {it.assigned_name.split(' ')[0]}</span>{/if}
								</span>
							</span>
							{#if it.unread > 0}<span class="cv-badge" aria-label="{it.unread} não lidas">{it.unread}</span>{/if}
						</button>
					{/each}
				{/if}
			</aside>

			<section class="cv-pane card" aria-label="Conversa">
				{#if !selId}
					<div class="cv-empty"><Icon name="msg" /><p>Escolha uma conversa para ler e responder.</p></div>
				{:else if curFailed}
					<Empty text="Não foi possível abrir esta conversa."><button class="btn" onclick={() => loadCur()}><Icon name="refresh" />Tentar de novo</button></Empty>
				{:else if !cur || !c}
					<div class="skeleton" style="height:100%;min-height:360px"></div>
				{:else}
					<header class="cv-head">
						<button class="btn icon ghost mob-only" onclick={() => (selId = null)} aria-label="Voltar às conversas"><Icon name="l" /></button>
						<span class="av" aria-hidden="true">{initials(who(c))}</span>
						<div class="grow" style="min-width:0">
							<b>{who(c)}</b>
							<div class="sec" style="font-size:13px">
								{phoneBR(c.phone)}
								{#if c.client_id} · <a href="/clientes/{c.client_id}">Ver cadastro</a>{:else if canReply} · <button class="lnk" onclick={() => (linkOpen = !linkOpen)}>Ligar a um cadastro</button>{/if}
							</div>
						</div>
						{#if canReply}
							<select class="inp" style="width:auto;max-width:180px" aria-label="Responsável"
								value={c.assigned_to ?? ''}
								onchange={(e) => act('assign', { user_id: e.currentTarget.value || null }, 'Responsável atualizado')}>
								<option value="">Sem responsável</option>
								{#each list.agents.filter((a) => list!.can_view_all || a.id === session.me?.user.id || a.id === c.assigned_to) as a (a.id)}
									<option value={a.id}>{a.name}</option>
								{/each}
							</select>
							{#if c.status === 'open'}
								<button class="btn" onclick={() => act('close', {}, 'Conversa encerrada')}><Icon name="check" /><span class="opt">Encerrar</span></button>
							{:else}
								<button class="btn" onclick={() => act('reopen', {}, 'Conversa reaberta')}><Icon name="undo" /><span class="opt">Reabrir</span></button>
							{/if}
						{/if}
					</header>
					{#if cur.assistant}
						<div class="cv-bot" class:paused={cur.assistant.paused} role="status">
							<Icon name="msg" />
							<span class="grow">{#if cur.assistant.paused}Assistente parado{cur.assistant.reason ? `: ${cur.assistant.reason}` : ''}.{:else}O assistente está respondendo esta conversa.{/if}</span>
							{#if canReply}
								{#if cur.assistant.paused}<button class="btn" onclick={() => assistant(false)}>Devolver ao assistente</button>
								{:else}<button class="btn" onclick={() => assistant(true)}>Assumir</button>{/if}
							{/if}
						</div>
					{/if}
					{#if linkOpen}
						<div class="cv-link">
							<input class="inp" type="search" placeholder="Buscar cliente por nome ou telefone" aria-label="Buscar cliente" bind:value={term} />
							{#each found as f (f.id)}
								<button class="cv-found" onclick={() => link(f)}><b>{f.full_name}</b><span class="sec">{phoneBR(f.phone)}</span></button>
							{/each}
							{#if term.trim().length >= 2 && !found.length}<p class="sec">Nenhuma cliente encontrada. <a href="/clientes">Cadastrar</a></p>{/if}
						</div>
					{/if}

					<div class="cv-thread" bind:this={thread} role="log" aria-live="polite">
						{#each cur.messages as m, i (m.id)}
							{@const day = new Date(m.at).toDateString()}
							{#if i === 0 || new Date(cur.messages[i - 1]!.at).toDateString() !== day}
								<div class="cv-day sec">{new Date(m.at).toLocaleDateString('pt-BR', { weekday: 'long', day: '2-digit', month: 'long' })}</div>
							{/if}
							<div class="bub {m.direction}">
								{#if m.direction === 'out' && m.kind !== 'inbox_reply'}<span class="bub-kind">{kindLabel(m.kind)}</span>{/if}
								<span class="bub-body">{m.body}</span>
								<span class="bub-foot">
									{#if m.direction === 'out' && m.author_name}{m.author_name.split(' ')[0]} · {/if}{timeBR(m.at)}
									{#if m.status}<span class="tag" title={m.error ?? ''}><i style="background:{STATUS_DOT[m.status]}"></i>{STATUS_LABEL[m.status]}</span>{/if}
								</span>
							</div>
						{/each}
					</div>

					{#if !canReply}
						<p class="sec cv-note">Você pode ler as conversas, mas responder exige permissão para editar clientes.</p>
					{:else if cur.window_left_secs <= 0}
						<div class="banner warn cv-note" role="status"><Icon name="clock" />
							{c.last_inbound_at ? `A última mensagem da cliente foi em ${dateTimeBR(c.last_inbound_at)}.` : 'A cliente ainda não escreveu por aqui.'}
							O WhatsApp só aceita resposta livre até 24 horas depois da mensagem dela. Use um lembrete ou automação, ou aguarde ela escrever de novo.</div>
					{:else}
						<div class="cv-compose">
							{#if (slash !== null || quickOpen) && quickShown.length}
								<div class="cv-quick card" role="listbox" aria-label="Respostas rápidas">
									{#each quickShown as r, i (r.id)}
										<button role="option" aria-selected={i === quickIx} class:on={i === quickIx} onclick={() => pick(r)} onmouseenter={() => (quickIx = i)}>
											<b>/{r.shortcut}</b> <span>{r.title}</span><span class="sec cv-qt">{r.text}</span>
										</button>
									{/each}
								</div>
							{/if}
							{#if sendErr}<div class="banner err" role="alert">{sendErr}</div>{/if}
							<div class="cv-inrow">
								<button class="btn icon ghost" onclick={() => (quickOpen = !quickOpen)} aria-label="Respostas rápidas" aria-expanded={quickOpen} title="Respostas rápidas (ou digite /)"><Icon name="list" /></button>
								<textarea class="inp" rows="2" bind:this={box} bind:value={text} onkeydown={onKey}
									oninput={() => { if (!text) usedQuick = null; }}
									placeholder="Escreva a resposta. Digite / para respostas rápidas." aria-label="Resposta"></textarea>
								<button class="btn pri" disabled={sending || !text.trim()} onclick={send}><Icon name="send" />Enviar</button>
							</div>
							<span class="sec cv-help">Resposta livre por mais {windowText(cur.window_left_secs)} · Ctrl+Enter envia</span>
						</div>
					{/if}
				{/if}
			</section>
		</div>
	{/if}
</Page>

<Inspector open={simOpen} title="Simular mensagem" subtitle="Teste a caixa sem WhatsApp conectado" onclose={() => (simOpen = false)}>
	<p class="sec">A mensagem entra como se a cliente tivesse escrito no WhatsApp do salão. Se o celular for de uma cliente cadastrada, a conversa já aparece ligada a ela.</p>
	<Field label="Celular" id="sim-phone" error={simErr.phone}><input id="sim-phone" class="inp" inputmode="tel" bind:value={sim.phone} placeholder="(11) 98765-4321" /></Field>
	<Field label="Nome no WhatsApp" id="sim-name" help="Opcional"><input id="sim-name" class="inp" bind:value={sim.name} /></Field>
	<Field label="Mensagem" id="sim-body" error={simErr.body}><textarea id="sim-body" class="inp" rows="3" bind:value={sim.body}></textarea></Field>
	{#snippet footer()}
		<button class="btn" onclick={() => (simOpen = false)}>Cancelar</button>
		<button class="btn pri" onclick={simulate}><Icon name="send" />Receber mensagem</button>
	{/snippet}
</Inspector>

<style>
	.cv-search { width: 200px; }
	@media (max-width: 760px) { .cv-search { width: 100%; flex: 1 1 140px; } }
	.cv-ban { margin-bottom: 12px; border-radius: 12px; }
	.cv { display: grid; grid-template-columns: 340px minmax(0, 1fr); gap: 12px; height: max(460px, calc(100dvh - 340px)); }
	.cv-list { overflow-y: auto; padding: 4px; }
	.cv-pane { display: flex; flex-direction: column; min-height: 0; padding: 0; overflow: hidden; }
	.cv-empty { display: grid; place-items: center; gap: 8px; text-align: center; color: var(--text2); padding: 40px 24px; height: 100%; align-content: center; }
	.cv-empty :global(.i) { width: 32px; height: 32px; opacity: 0.5; }
	.cv-row { display: flex; gap: 10px; align-items: flex-start; width: 100%; text-align: left; padding: 10px; border: 0; background: none; border-radius: 10px; cursor: pointer; color: inherit; font: inherit; }
	.cv-row:hover { background: var(--fill); }
	.cv-row.sel { background: color-mix(in srgb, var(--accent) 14%, transparent); }
	.av { flex: none; width: 36px; height: 36px; border-radius: 50%; display: grid; place-items: center; background: var(--fill2); font-size: 13px; font-weight: 600; }
	.cv-mid { flex: 1; min-width: 0; display: grid; gap: 2px; }
	.cv-top { display: flex; gap: 8px; align-items: baseline; }
	.cv-top b { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 500; }
	.cv-top b.unread { font-weight: 700; }
	.cv-when { font-size: 12px; flex: none; }
	.cv-prev { font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.cv-meta { display: flex; gap: 8px; align-items: center; font-size: 12px; min-height: 0; }
	.cv-meta:empty { display: none; }
	.cv-badge { flex: none; align-self: center; min-width: 20px; height: 20px; padding: 0 6px; border-radius: 10px; background: var(--accent); color: var(--on-accent, #fff); font-size: 12px; font-weight: 600; display: grid; place-items: center; }
	.cv-head { display: flex; gap: 10px; align-items: center; padding: 12px 14px; border-bottom: 1px solid var(--sep); flex-wrap: wrap; }
	.cv-link { padding: 10px 14px; border-bottom: 1px solid var(--sep); display: grid; gap: 6px; }
	.cv-found { display: flex; justify-content: space-between; gap: 8px; padding: 8px 10px; border: 0; background: var(--fill); border-radius: 8px; cursor: pointer; font: inherit; color: inherit; }
	.lnk { border: 0; background: none; padding: 0; color: var(--accent); cursor: pointer; font: inherit; }
	.cv-thread { flex: 1; overflow-y: auto; padding: 14px; display: flex; flex-direction: column; gap: 6px; background: var(--bg); }
	.cv-day { align-self: center; font-size: 12px; padding: 8px 0 4px; }
	.cv-day::first-letter { text-transform: uppercase; }
	.bub { max-width: min(560px, 80%); padding: 8px 12px; border-radius: 14px; display: grid; gap: 4px; line-height: 1.4; }
	.bub.in { align-self: flex-start; background: var(--surface); border-bottom-left-radius: 4px; box-shadow: 0 0 0 1px var(--sep); }
	.bub.out { align-self: flex-end; background: color-mix(in srgb, var(--st-conf) 16%, var(--surface)); border-bottom-right-radius: 4px; }
	.bub-body { white-space: pre-wrap; overflow-wrap: anywhere; }
	.bub-kind { font-size: 12px; color: var(--text2); font-weight: 600; }
	.bub-foot { display: flex; gap: 8px; align-items: center; justify-content: flex-end; font-size: 11px; color: var(--text2); }
	.bub-foot .tag { font-size: 11px; }
	.cv-bot { display: flex; align-items: center; gap: 8px; padding: 8px 14px; border-bottom: 1px solid var(--sep); font-size: 13px; background: color-mix(in srgb, var(--accent) 8%, var(--surface)); }
	.cv-bot.paused { background: color-mix(in srgb, var(--st-agu) 12%, var(--surface)); }
	.cv-bot .grow { flex: 1; min-width: 0; }
	.cv-note { margin: 0; padding: 12px 14px; border-top: 1px solid var(--sep); border-radius: 0; }
	.cv-compose { position: relative; border-top: 1px solid var(--sep); padding: 10px 12px; display: grid; gap: 6px; }
	.cv-inrow { display: flex; gap: 8px; align-items: flex-end; }
	.cv-inrow textarea { flex: 1; resize: none; min-height: 44px; max-height: 160px; }
	.cv-help { font-size: 12px; }
	.cv-quick { position: absolute; left: 12px; right: 12px; bottom: calc(100% - 4px); max-height: 260px; overflow-y: auto; padding: 4px; z-index: 5; box-shadow: var(--shadow-lg, 0 8px 24px rgb(0 0 0 / 0.18)); }
	.cv-quick button { display: grid; grid-template-columns: auto 1fr; column-gap: 8px; width: 100%; text-align: left; border: 0; background: none; padding: 8px 10px; border-radius: 8px; cursor: pointer; font: inherit; color: inherit; }
	.cv-quick button.on { background: var(--fill); }
	.cv-qt { grid-column: 1 / -1; font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	@media (max-width: 760px) {
		.opt { display: none; }
		.cv { grid-template-columns: 1fr; height: max(420px, calc(100dvh - 300px)); }
		.cv.has-sel .cv-list { display: none; }
		.cv:not(.has-sel) .cv-pane { display: none; }
		.bub { max-width: 88%; }
	}
</style>
