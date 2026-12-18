<script lang="ts">
	// Assistente de agendamento no WhatsApp (MK-12): liga e desliga, define o
	// que ele pode fazer, mostra os números dos últimos 30 dias e tem um
	// simulador de conversa para testar antes de ligar de verdade.
	import { ApiError, get, post, put, qs } from '#lib/api/client.ts';
	import type { AssistantSettings, AssistantView, Conversation, ConversationDetail, InboxList } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { timeBR } from '#lib/format.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Field from '#lib/ui/Field.svelte';

	let data = $state<AssistantView | null>(null);
	let failed = $state(false);
	let f = $state<AssistantSettings | null>(null);
	async function load() {
		try {
			data = await get<AssistantView>('/assistant');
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
			data = await put<AssistantView>('/assistant', f);
			f = structuredClone($state.snapshot(data.settings));
			toasts.show(data.settings.enabled ? 'Assistente ligado' : 'Assistente desligado');
		} catch (x) {
			if (x instanceof ApiError && x.field) errs = { [x.field]: x.message };
			else toasts.error(x);
		} finally {
			busy = false;
		}
	}

	// ---- simulador ----
	const SIM_PHONE = '(11) 90000-0001';
	let conv = $state<ConversationDetail | null>(null);
	let text = $state('');
	let sending = $state(false);
	let box = $state<HTMLElement>();
	const SAMPLES = ['Oi!', 'Quanto custa?', 'Quero marcar amanhã à tarde', 'Quais são meus horários?', 'Quero remarcar', 'Falar com atendente'];
	async function send(body = text) {
		if (!body.trim() || sending) return;
		sending = true;
		try {
			const c = await post<Conversation>('/inbox/simulate', { phone: SIM_PHONE, name: 'Teste do assistente', body });
			conv = await get<ConversationDetail>(`/inbox/${c.id}`);
			text = '';
			requestAnimationFrame(() => box?.scrollTo({ top: box.scrollHeight }));
		} catch (x) {
			toasts.error(x);
		} finally {
			sending = false;
		}
	}
	async function restart() {
		if (!conv) return;
		try {
			await post(`/inbox/${conv.conversation.id}/assistant`, { paused: false });
			conv = await get<ConversationDetail>(`/inbox/${conv.conversation.id}`);
			toasts.show('Conversa devolvida ao assistente');
		} catch (x) {
			toasts.error(x);
		}
	}
	// Retoma a conversa de teste que já existe (ao voltar para a tela).
	async function resume() {
		try {
			const l = await get<InboxList>(`/inbox${qs({ q: '900000001' })}`);
			const c = l.items.find((x) => x.phone.endsWith('11900000001'));
			if (c) {
				conv = await get<ConversationDetail>(`/inbox/${c.id}`);
				requestAnimationFrame(() => box?.scrollTo({ top: box.scrollHeight }));
			}
		} catch {
			/* sem conversa de teste: começa vazia */
		}
	}
	resume();
	const recent = $derived(conv ? conv.messages.slice(-30) : []);
</script>

{#if failed}
	<Empty text="Não foi possível carregar o assistente."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !data || !f}
	<div class="skeleton" style="height:320px"></div>
{:else}
	{@const st = data.stats}
	<div class="kpis" style="grid-template-columns:repeat(auto-fit,minmax(140px,1fr))">
		<div class="kpi"><span class="cap">Conversas atendidas</span><span class="v">{st.conversations}</span><small>Últimos 30 dias</small></div>
		<div class="kpi"><span class="cap">Horários marcados</span><span class="v">{st.booked}</span><small>Entram como "a confirmar"</small></div>
		<div class="kpi"><span class="cap">Remarcados</span><span class="v">{st.rescheduled}</span><small>Pela própria cliente</small></div>
		<div class="kpi"><span class="cap">Cancelados</span><span class="v">{st.cancelled}</span><small>Dentro do prazo</small></div>
		<div class="kpi"><span class="cap">Passados à equipe</span><span class="v">{st.handoffs}</span><small>Pedido, dúvida ou falha</small></div>
	</div>

	{#if !data.booking_enabled}
		<div class="banner warn" role="status"><Icon name="clock" />A reserva online está desligada. O assistente responde preços, mas só marca horários com ela ligada, porque usa as mesmas regras (serviços, profissionais, antecedência e prazo de cancelamento). <a href="/marketing?visao=pagina">Abrir Página e reserva</a></div>
	{/if}

	<div class="as-grid">
		<section class="card as-box">
			<label class="sw-row"><span><b>Assistente no WhatsApp</b><span class="sec as-sub">Responde as mensagens que chegam na caixa de entrada, a qualquer hora.</span></span>
				<input type="checkbox" class="sw" bind:checked={f.enabled} disabled={!data.can_edit} /></label>
			<div class="as-fields" class:off={!f.enabled}>
				<Field label="Nome do assistente" id="as-name" error={errs.name} help="Aparece na saudação: “Eu sou a Lia, assistente virtual do salão”.">
					<input id="as-name" class="inp" bind:value={f.name} maxlength="40" disabled={!data.can_edit} />
				</Field>
				<div class="as-h"><b>O que ele pode fazer</b><span class="sec">Preços e próximos horários sempre. O que estiver desligado vai para a equipe.</span></div>
				<label class="sw-row"><span>Marcar horários<span class="sec as-sub">Sem sinal obrigatório. Se a reserva pede sinal, ele manda o link da página.</span></span><input type="checkbox" class="sw" bind:checked={f.can_book} disabled={!data.can_edit} /></label>
				<label class="sw-row"><span>Remarcar<span class="sec as-sub">Marca o novo horário e só então cancela o antigo.</span></span><input type="checkbox" class="sw" bind:checked={f.can_reschedule} disabled={!data.can_edit} /></label>
				<label class="sw-row"><span>Cancelar<span class="sec as-sub">Só dentro do prazo de cancelamento online; fora dele, chama a equipe.</span></span><input type="checkbox" class="sw" bind:checked={f.can_cancel} disabled={!data.can_edit} /></label>
			</div>
			<ul class="sec as-list">
				<li>Ele para e avisa a equipe quando a cliente pede uma pessoa, quando não entende duas vezes seguidas ou se ficar fora do ar.</li>
				<li>Conversa com responsável na equipe fica com a pessoa. Para devolver, use “Devolver ao assistente” na conversa.</li>
				<li>Toda marcação, remarcação e cancelamento entra na auditoria e gera aviso para quem gerencia.</li>
				<li>Leitura das mensagens: {data.provider === 'simulado' ? 'palavras-chave em português (provedor de IA ainda não contratado)' : data.provider}.</li>
			</ul>
			{#if !data.whatsapp_connected}
				<p class="sec as-note"><Icon name="msg" /> O número do WhatsApp ainda não está ligado à caixa de entrada. Até lá, teste pelo simulador.</p>
			{/if}
			{#if data.can_edit}
				<div style="display:flex;gap:8px;justify-content:flex-end">
					{#if dirty}<button class="btn" onclick={() => { f = structuredClone($state.snapshot(data!.settings)); errs = {}; }}>Desfazer</button>{/if}
					<button class="btn pri" disabled={busy || !dirty} onclick={save}>Salvar</button>
				</div>
			{:else}
				<p class="sec">Só quem edita o Marketing muda o assistente.</p>
			{/if}
		</section>

		<section class="card as-box as-sim">
			<div class="as-bar"><b>Simulador</b>{#if conv?.assistant?.paused}<button class="btn" onclick={restart}><Icon name="undo" />Devolver ao assistente</button>{/if}</div>
			{#if !data.simulated_messenger || !data.can_edit}
				<Empty text={data.can_edit ? 'O simulador só existe enquanto o WhatsApp não envia de verdade. Teste mandando uma mensagem para o número do salão.' : 'Só quem edita o Marketing usa o simulador.'} />
			{:else if !data.settings.enabled}
				<Empty text="Ligue o assistente e salve para testar a conversa aqui." />
			{:else}
				<div class="as-thread" bind:this={box} role="log" aria-live="polite">
					{#if !recent.length}
						<p class="sec as-hint">Escreva como se fosse uma cliente. A conversa de teste aparece também na caixa de entrada, com o número {SIM_PHONE}.</p>
					{/if}
					{#each recent as m (m.id)}
						<div class="bub {m.direction}">
							{#if m.direction === 'out'}<span class="bub-kind">{m.kind === 'assistant_reply' ? data.settings.name : (m.author_name ?? 'Salão')}</span>{/if}
							<span class="bub-body">{m.body}</span>
							<span class="bub-foot">{timeBR(m.at)}</span>
						</div>
					{/each}
					{#if conv?.assistant?.paused}
						<div class="banner warn as-paused" role="status"><Icon name="clock" />Assistente parado nesta conversa{conv.assistant.reason ? `: ${conv.assistant.reason}` : ''}.</div>
					{/if}
				</div>
				<div class="as-chips">
					{#each SAMPLES as s0, i (i)}<button class="chip" onclick={() => send(s0)} disabled={sending}>{s0}</button>{/each}
				</div>
				<form class="as-compose" onsubmit={(e) => { e.preventDefault(); send(); }}>
					<input class="inp" aria-label="Mensagem de teste" placeholder="Mensagem da cliente" bind:value={text} maxlength="500" />
					<button class="btn pri" disabled={sending || !text.trim()}><Icon name="send" /><span class="opt">Enviar</span></button>
				</form>
			{/if}
		</section>
	</div>
{/if}

<style>
	.as-grid { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 16px; align-items: start; margin-top: 16px; }
	@media (max-width: 1000px) { .as-grid { grid-template-columns: 1fr; } }
	.as-box { padding: 16px; display: grid; gap: 12px; }
	.as-sub { display: block; font-size: 13px; font-weight: 400; margin-top: 2px; }
	.as-fields { display: grid; gap: 10px; }
	.off { opacity: 0.55; }
	.as-h { display: grid; gap: 2px; margin-top: 4px; }
	.as-h .sec { font-size: 13px; }
	.as-list { margin: 0; padding-left: 18px; font-size: 13px; line-height: 1.5; }
	.as-note { margin: 0; font-size: 13px; display: flex; gap: 6px; align-items: center; }
	.as-bar { display: flex; align-items: center; justify-content: space-between; gap: 8px; min-height: 36px; }
	.as-thread { display: flex; flex-direction: column; gap: 8px; height: min(420px, 55vh); overflow-y: auto; padding: 12px; border-radius: 12px; background: color-mix(in srgb, var(--sep) 35%, transparent); }
	.as-hint { margin: auto 0; text-align: center; font-size: 13px; }
	.as-paused { margin: 4px 0 0; font-size: 13px; }
	.bub { max-width: 85%; padding: 8px 12px; border-radius: 14px; display: grid; gap: 4px; line-height: 1.4; }
	.bub.in { align-self: flex-end; background: color-mix(in srgb, var(--st-conf) 16%, var(--surface)); border-bottom-right-radius: 4px; }
	.bub.out { align-self: flex-start; background: var(--surface); border-bottom-left-radius: 4px; box-shadow: 0 0 0 1px var(--sep); }
	.bub-body { white-space: pre-wrap; overflow-wrap: anywhere; }
	.bub-kind { font-size: 12px; color: var(--accent); font-weight: 600; }
	.bub-foot { font-size: 11px; color: var(--text2); text-align: right; }
	.as-chips { display: flex; flex-wrap: wrap; gap: 6px; }
	.chip { border: 1px solid var(--sep); background: var(--surface); color: var(--text); border-radius: 999px; padding: 4px 10px; font-size: 13px; cursor: pointer; }
	.chip:hover { border-color: var(--accent); }
	.as-compose { display: flex; gap: 8px; }
	.as-compose .inp { flex: 1; min-width: 0; margin: 0; }
</style>
