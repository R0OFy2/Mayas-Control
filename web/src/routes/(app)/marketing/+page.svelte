<script lang="ts">
	// Marketing e relacionamento (seção 5.10).
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { session } from '#lib/stores/session.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import Promotions from '#lib/marketing/Promotions.svelte';
	import Reviews from '#lib/marketing/Reviews.svelte';
	import Automations from '#lib/marketing/Automations.svelte';
	import Messages from '#lib/marketing/Messages.svelte';
	import PublicPage from '#lib/marketing/PublicPage.svelte';
	import QuickReplies from '#lib/marketing/QuickReplies.svelte';
	import Cashback from '#lib/marketing/Cashback.svelte';
	import Loyalty from '#lib/marketing/Loyalty.svelte';
	import Assistant from '#lib/marketing/Assistant.svelte';
	import Listings from '#lib/marketing/Listings.svelte';

	type View = 'promocoes' | 'automacoes' | 'mensagens' | 'respostas' | 'cashback' | 'fidelidade' | 'assistente' | 'avaliacoes' | 'pagina' | 'google';
	let view = $state<View>((page.url.searchParams.get('visao') as View) || 'promocoes');
	let newPromo = $state(0);
	let runAuto = $state(0);
	let newQuick = $state(0);
	$effect(() => {
		const u = new URL(page.url.href);
		u.searchParams.set('visao', view);
		if (u.search !== page.url.search) goto(u.pathname + u.search, { replace: true, shallow: true });
	});
</script>

<Page title="Marketing">
	{#snippet actions()}
		<span class="sp"></span>
		<Seg label="Seção" bind:value={view} options={[['promocoes', 'Promoções'], ['automacoes', 'Automações'], ['mensagens', 'Mensagens'], ['respostas', 'Respostas rápidas'], ['cashback', 'Cashback'], ['fidelidade', 'Fidelidade'], ['assistente', 'Assistente'], ['avaliacoes', 'Avaliações'], ['pagina', 'Página e reserva'], ['google', 'Google e Instagram']]} />
		{#if view === 'promocoes' && session.can('marketing', 'create')}
			<button class="btn pri" onclick={() => newPromo++}><Icon name="plus" />Nova promoção</button>
		{:else if view === 'automacoes' && session.can('marketing', 'edit')}
			<button class="btn" onclick={() => runAuto++}><Icon name="send" />Rodar agora</button>
		{:else if view === 'respostas' && session.can('marketing', 'edit')}
			<button class="btn pri" onclick={() => newQuick++}><Icon name="plus" />Nova resposta</button>
		{/if}
	{/snippet}
	{#if view === 'promocoes'}<Promotions newSignal={newPromo} />
	{:else if view === 'automacoes'}<Automations runSignal={runAuto} />
	{:else if view === 'mensagens'}<Messages />
	{:else if view === 'respostas'}<QuickReplies newSignal={newQuick} />
	{:else if view === 'cashback'}<Cashback />
	{:else if view === 'fidelidade'}<Loyalty />
	{:else if view === 'assistente'}<Assistant />
	{:else if view === 'avaliacoes'}<Reviews />
	{:else if view === 'pagina'}<PublicPage />
	{:else if view === 'google'}<Listings />{/if}
</Page>
