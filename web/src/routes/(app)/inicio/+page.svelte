<script lang="ts">
	// Onboarding guiado (CF-06): checklist de configuração.
	import { session } from '#lib/stores/session.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Icon from '#lib/ui/Icon.svelte';

	const steps = [
		{ key: 'company', label: 'Dados da empresa', help: 'Nome, CNPJ, telefone e endereço.', href: '/ajustes/empresa' },
		{ key: 'team', label: 'Cadastrar a equipe', help: 'Profissionais, expediente e quem agenda online.', href: '/equipe' },
		{ key: 'catalog', label: 'Serviços e preços', help: 'Duração, preço e comissão de cada serviço.', href: '/catalogo' },
		{ key: 'clients', label: 'Trazer seus clientes', help: 'Importe a planilha do sistema anterior.', href: '/clientes' },
		{ key: 'first_appointment', label: 'Primeiro agendamento', help: 'Clique num horário vazio da agenda.', href: '/agenda' },
		{ key: 'public_page', label: 'Página do salão', help: 'Ative o agendamento online pelo celular.', href: '/marketing' }
	];
	const done = $derived(session.me?.tenant.onboarding ?? {});
	const count = $derived(steps.filter((s) => done[s.key]).length);
</script>

<Page title="Primeiros passos" subtitle="{count} de {steps.length} concluídos">
	<div class="settings-list">
		<div class="prog" style="height:8px"><span style="width:{(count / steps.length) * 100}%"></span></div>
		<div class="list card">
			{#each steps as s (s.key)}
				<a class="li" href={s.href} style="color:inherit;text-decoration:none">
					<span class="ico" style="background:{done[s.key] ? 'var(--st-conf)' : 'var(--fill2)'};width:28px;height:28px;border-radius:50%;display:grid;place-items:center">
						{#if done[s.key]}<Icon name="check" />{/if}
					</span>
					<div class="grow">{s.label}<small>{s.help}</small></div>
					<Icon name="r" />
				</a>
			{/each}
		</div>
	</div>
</Page>
