<script lang="ts">
	// Ajuda com IA (PL-06): o assistente lê a tela aberta e um resumo da conta
	// (nunca dados das clientes) e passa para uma pessoa da equipe Mayas em
	// um clique. Painel lateral, sem bloquear a tela.
	import { tick } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { ApiError, get, post } from '#lib/api/client.ts';
	import type { SupportView, SupportLink } from '#lib/api/types.ts';
	import { timeBR } from '#lib/format.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';

	let { open = $bindable(false) }: { open?: boolean } = $props();
	let v = $state<SupportView | null>(null);
	let failed = $state(false);
	let text = $state('');
	let busy = $state(false);
	let err = $state('');
	let list = $state<HTMLDivElement>();
	const path = $derived(page.url.pathname);

	async function load() {
		try {
			v = await get<SupportView>(`/support?page=${encodeURIComponent(path)}`);
			failed = false;
			if (session.me) session.me.support_unread = false;
			scroll();
		} catch {
			failed = true;
		}
	}
	async function scroll() {
		await tick();
		list?.scrollTo({ top: list.scrollHeight });
	}
	$effect(() => {
		if (open) load();
	});
	// Esperando a equipe: confere a cada 10 s enquanto o painel está aberto.
	$effect(() => {
		const st = v?.conversation?.status;
		if (!open || (st !== 'waiting' && st !== 'staff')) return;
		const t = setInterval(load, 10000);
		return () => clearInterval(t);
	});

	async function send(body = text) {
		if (!body.trim() || busy) return;
		busy = true;
		err = '';
		try {
			v = await post<SupportView>('/support/messages', { body, page: path });
			text = '';
			scroll();
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível enviar.';
		} finally {
			busy = false;
		}
	}
	async function handoff() {
		busy = true;
		try {
			v = await post<SupportView>('/support/handoff', { page: path });
			scroll();
		} catch (x) {
			toasts.error(x);
		} finally {
			busy = false;
		}
	}
	async function close() {
		try {
			await post('/support/close');
			await load();
		} catch (x) {
			toasts.error(x);
		}
	}
	function follow(l: SupportLink) {
		if (l.href === '#handoff') handoff();
		else goto(l.href);
	}
	function key(e: KeyboardEvent) {
		if (e.key === 'Enter' && !e.shiftKey) {
			e.preventDefault();
			send();
		}
	}
	const status = $derived(v?.conversation?.status ?? 'bot');
	const SUGGEST = ['Como funciona esta tela?', 'As mensagens de lembrete não chegam', 'Como fecho a comissão do mês?'];
</script>

<Inspector bind:open title="Ajuda" subtitle={status === 'bot' ? 'Assistente do Mayas Control' : status === 'closed' ? '' : 'Com a equipe Mayas'}>
	{#if failed}
		<Empty text="Não foi possível abrir a ajuda."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
	{:else if !v}
		<div class="skeleton" style="height:240px"></div>
	{:else}
		<div class="hp" bind:this={list} aria-live="polite">
			<div class="b bot"><p>{v.greeting}</p></div>
			{#if v.messages.length === 0}
				<div class="sug">
					{#each SUGGEST as s (s)}<button class="btn sm" onclick={() => send(s)}>{s}</button>{/each}
				</div>
			{/if}
			{#each v.messages as m (m.id)}
				{#if m.author === 'system'}
					<p class="sys">{m.body}</p>
				{:else}
					<div class="b" class:me={m.author === 'user'} class:bot={m.author === 'assistant'} class:staff={m.author === 'staff'}>
						{#if m.author === 'staff'}<span class="who"><Icon name="user" />{m.staff_name} · equipe Mayas</span>{/if}
						<p>{m.body}</p>
						{#if m.links.length}
							<div class="lk">
								{#each m.links as l, i (i)}
									<button class="btn sm" class:pri={l.href === '#handoff'} disabled={l.href === '#handoff' && status !== 'bot'} onclick={() => follow(l)}>{l.label}{#if l.href !== '#handoff'}<Icon name="r" />{/if}</button>
								{/each}
							</div>
						{/if}
						<time datetime={m.created_at}>{timeBR(m.created_at)}</time>
					</div>
				{/if}
			{/each}
			{#if busy && status === 'bot'}<div class="b bot typing" aria-label="Assistente escrevendo"><span></span><span></span><span></span></div>{/if}
		</div>
	{/if}
	{#snippet footer()}
		{#if v}
			<div class="hp-f">
				{#if status === 'waiting'}
					<p class="st"><span class="pulse"></span>Esperando a equipe Mayas ({v.hours}).</p>
				{:else if status === 'staff'}
					<p class="st">Em atendimento com a equipe Mayas.</p>
				{/if}
				<div class="cmp">
					<textarea class="inp" rows="2" maxlength="2000" placeholder={status === 'bot' ? 'Pergunte como fazer algo…' : 'Escreva para a equipe…'} aria-label="Mensagem" aria-invalid={!!err} bind:value={text} onkeydown={key}></textarea>
					<button class="btn pri icon" aria-label="Enviar" disabled={busy || !text.trim()} onclick={() => send()}><Icon name="send" /></button>
				</div>
				{#if err}<p class="err" role="alert">{err}</p>{/if}
				<div class="act">
					{#if status === 'bot'}
						<button class="btn" disabled={busy} onclick={handoff}><Icon name="user" />Falar com uma pessoa</button>
					{/if}
					<span class="sp"></span>
					{#if v.conversation}<button class="btn ghost sm" onclick={close}>Encerrar conversa</button>{/if}
				</div>
				<p class="note">O assistente vê a tela aberta e um resumo da conta, nunca os dados das suas clientes.{#if v.simulated}{' '}Responde pela base de ajuda do sistema.{/if}</p>
			</div>
		{/if}
	{/snippet}
</Inspector>

<style>
	.hp { display: flex; flex-direction: column; gap: 10px; max-height: calc(100dvh - 330px); overflow-y: auto; padding: 2px 2px 8px; }
	.b { max-width: 88%; border-radius: 14px; padding: 9px 12px 6px; display: grid; gap: 6px; background: var(--fill2); align-self: flex-start; border-bottom-left-radius: 4px; }
	.b p { margin: 0; white-space: pre-wrap; line-height: 1.42; font-size: 14px; }
	.b.me { align-self: flex-end; background: color-mix(in srgb, var(--accent) 14%, var(--surface)); border-radius: 14px; border-bottom-right-radius: 4px; }
	.b.staff { background: var(--surface); box-shadow: 0 0 0 1px var(--accent); }
	.who { display: inline-flex; align-items: center; gap: 4px; font-size: 12px; font-weight: 600; color: var(--accent); }
	.who :global(.i) { width: 13px; height: 13px; }
	.b time { font-size: 11px; color: var(--text2); justify-self: end; }
	.lk { display: flex; flex-wrap: wrap; gap: 6px; }
	.lk .btn { gap: 4px; }
	.lk :global(.i) { width: 12px; height: 12px; }
	.sys { align-self: center; text-align: center; font-size: 12px; color: var(--text2); margin: 4px 16px; line-height: 1.4; }
	.sug { display: flex; flex-direction: column; align-items: flex-start; gap: 6px; }
	.typing { flex-direction: row; display: flex; gap: 4px; padding: 12px 14px; }
	.typing span { width: 6px; height: 6px; border-radius: 50%; background: var(--text2); animation: blink 1.2s infinite; }
	.typing span:nth-child(2) { animation-delay: 0.2s; }
	.typing span:nth-child(3) { animation-delay: 0.4s; }
	@keyframes blink { 0%, 80%, 100% { opacity: 0.25; } 40% { opacity: 1; } }
	.hp-f { display: grid; gap: 8px; width: 100%; }
	.st { margin: 0; font-size: 13px; color: var(--text2); display: flex; align-items: center; gap: 8px; }
	.pulse { width: 8px; height: 8px; border-radius: 50%; background: var(--st-agu); animation: blink 1.6s infinite; }
	.cmp { display: flex; gap: 8px; align-items: flex-end; }
	.cmp textarea { flex: 1; min-width: 0; width: auto; margin: 0; resize: none; }
	.cmp .btn { flex: none; width: 44px; height: 44px; padding: 0; justify-content: center; }
	.sp { flex: 1; }
	.act { display: flex; align-items: center; gap: 8px; }
	.note { margin: 0; font-size: 11px; color: var(--text2); line-height: 1.4; }
	.err { margin: 0; font-size: 13px; color: var(--danger); }
	@media (prefers-reduced-motion: reduce) { .typing span, .pulse { animation: none; } }
</style>
