<script lang="ts">
	// Configurações no estilo Ajustes: lista agrupada com ícone, rótulo e valor.
	import { session } from '#lib/stores/session.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Icon from '#lib/ui/Icon.svelte';

	let q = $state('');
	const groups = $derived([
		['Salão', [
			{ href: '/ajustes/empresa', icon: 'home', label: 'Dados da empresa', value: session.me?.tenant.name, show: session.can('settings') },
			{ href: '/ajustes/unidades', icon: 'home', label: 'Unidades', value: session.me && session.me.units.length > 1 ? `${session.me.units.length} unidades` : '', show: session.can('settings') },
			{ href: '/ajustes/assinatura', icon: 'card', label: 'Minha assinatura', value: '', show: session.me?.is_owner },
			{ href: '/ajustes/financeiro', icon: 'wallet', label: 'Financeiro e caixa', value: '', show: session.can('finance') || session.can('settings', 'edit') },
			{ href: '/ajustes/notas-fiscais', icon: 'rec', label: 'Notas fiscais', value: '', show: session.can('settings') || session.can('finance', 'view_all') },
			{ href: '/ajustes/comissoes', icon: 'pct', label: 'Regras de comissão', value: '', show: session.can('settings') },
			{ href: '/ajustes/recepcao', icon: 'print', label: 'App Recepção (impressora, gaveta e maquininha)', value: '', show: session.can('cash') || session.can('sales') },
			{ href: '/ajustes/fichas', icon: 'file', label: 'Anamneses e documentos', value: '', show: session.can('clients') }
		]],
		['Equipe e acesso', [
			{ href: '/ajustes/acessos', icon: 'lock', label: 'Acessos ao sistema', value: '', show: session.can('team', 'view_all') },
			{ href: '/ajustes/perfis', icon: 'shield', label: 'Perfis de acesso', value: '', show: session.me?.is_owner },
			{ href: '/ajustes/integracoes', icon: 'link', label: 'Integrações e exportação de dados', value: '', show: session.me?.is_owner }
		]],
		['Você', [
			{ href: '/ajustes/notificacoes', icon: 'bell', label: 'Notificações', value: '', show: true },
			{ href: '/ajustes/seguranca', icon: 'lock', label: 'Senha e aparelhos', value: '', show: true }
		]]
	] as const);
</script>

<Page title="Configurações">
	<div class="settings-list">
		<input class="inp" type="search" placeholder="Buscar nos ajustes" aria-label="Buscar nos ajustes" bind:value={q} />
		{#each groups as [g, items] (g)}
			{@const vis = items.filter((i) => i.show && i.label.toLowerCase().includes(q.toLowerCase()))}
			{#if vis.length}
				<div>
					<div class="lh">{g}</div>
					<div class="list card">
						{#each vis as it (it.href)}
							<a class="li" href={it.href} style="color:inherit;text-decoration:none">
								<span class="ico"><Icon name={it.icon} /></span>
								<span class="grow">{it.label}</span>
								{#if it.value}<span class="sec">{it.value}</span>{/if}
								<Icon name="r" />
							</a>
						{/each}
					</div>
				</div>
			{/if}
		{/each}
	</div>
</Page>
