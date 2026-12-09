<script lang="ts">
	import { goto } from '$app/navigation';
	import { get, post } from '#lib/api/client.ts';
	import type { Notification } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { dateTimeBR } from '#lib/format.ts';
	import Page from '#lib/ui/Page.svelte';
	import Empty from '#lib/ui/Empty.svelte';

	let list = $state<Notification[]>([]);
	const load = async () => (list = await get<Notification[]>('/me/notifications'));
	$effect(() => { load(); });

	async function readAll() {
		await post('/me/notifications/read-all');
		if (session.me) session.me.unread_notifications = 0;
		await load();
	}
	async function openN(n: Notification) {
		if (!n.read_at) {
			await post(`/me/notifications/${n.id}/read`);
			if (session.me) session.me.unread_notifications = Math.max(0, session.me.unread_notifications - 1);
		}
		if (n.link) await goto(n.link);
		else await load();
	}
</script>

<Page title="Notificações">
	{#snippet actions()}<span class="sp"></span><button class="btn" onclick={readAll}>Marcar todas como lidas</button> <a class="btn" href="/ajustes/notificacoes">Preferências</a>{/snippet}
	{#if !list.length}
		<Empty text="Nenhuma notificação por aqui." />
	{:else}
		<div class="list card" style="max-width:760px">
			{#each list as n (n.id)}
				<button class="li nav" style="min-height:var(--row);font-weight:{n.read_at ? 400 : 600}" onclick={() => openN(n)}>
					<span class="grow">{n.title}<small>{n.body} · {dateTimeBR(n.created_at)}</small></span>
				</button>
			{/each}
		</div>
	{/if}
</Page>
