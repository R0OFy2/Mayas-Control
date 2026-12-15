<script lang="ts">
	// Modelos de anamnese e de documento (AN-01, AN-03). Os três primeiros
	// vêm prontos; o salão edita, duplica ou cria os seus.
	import { get, post } from '#lib/api/client.ts';
	import type { FormTemplate } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { goto } from '$app/navigation';
	import Page from '#lib/ui/Page.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';

	let list = $state<FormTemplate[] | null>(null);
	let failed = $state(false);
	let showArchived = $state(false);
	let kind = $state<'anamnesis' | 'document'>('anamnesis');
	const canEdit = $derived(session.can('settings', 'edit'));

	async function load() {
		try {
			list = await get<FormTemplate[]>('/form-templates');
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		load();
	});
	const shown = $derived((list ?? []).filter((t) => t.kind === kind && (showArchived || t.active)));
	const archived = $derived((list ?? []).filter((t) => t.kind === kind && !t.active).length);
	async function dup(t: FormTemplate, e: Event) {
		e.stopPropagation();
		try {
			const n = await post<FormTemplate>(`/form-templates/${t.id}/duplicate`, {});
			toasts.show('Cópia criada');
			goto(`/ajustes/fichas/${n.id}`);
		} catch (x) {
			toasts.error(x);
		}
	}
	const count = (t: FormTemplate) => t.fields.filter((f) => f.kind !== 'section').length;
</script>

<Page title="Anamneses e documentos" subtitle="Modelos que a cliente preenche e assina pelo celular">
	{#snippet actions()}
		<Seg label="Tipo" bind:value={kind} options={[['anamnesis', 'Anamneses'], ['document', 'Termos e documentos']]} />
		<span class="sp"></span>
		{#if canEdit}<a class="btn pri" href="/ajustes/fichas/novo-{kind === 'anamnesis' ? 'anamnese' : 'documento'}"><Icon name="plus" />{kind === 'anamnesis' ? 'Nova anamnese' : 'Novo documento'}</a>{/if}
	{/snippet}

	<p class="help" style="margin:0 0 12px">
		{#if kind === 'anamnesis'}Perguntas de saúde e histórico antes do atendimento. As respostas ficam cifradas e só aparecem para a equipe com acesso a clientes; perguntas marcadas como alerta aparecem em destaque na ficha da cliente.
		{:else}Textos como termos de responsabilidade e autorizações. Use variáveis como {'{cliente}'} e {'{cpf}'}: o sistema preenche com os dados da cliente ao gerar.{/if}
	</p>

	{#if failed}
		<Empty text="Não foi possível carregar os modelos. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
	{:else if !list}
		<div class="skeleton" style="height:200px"></div>
	{:else if !shown.length}
		<Empty text={kind === 'anamnesis' ? 'Nenhuma anamnese ativa. Crie uma com as perguntas que o salão precisa.' : 'Nenhum documento ativo. Crie um termo com variáveis que se preenchem sozinhas.'}>
			{#if canEdit}<a class="btn pri" href="/ajustes/fichas/novo-{kind === 'anamnesis' ? 'anamnese' : 'documento'}"><Icon name="plus" />Criar modelo</a>{/if}
		</Empty>
	{:else}
		<table class="tbl">
			<thead><tr><th>Modelo</th><th class="num">{kind === 'anamnesis' ? 'Perguntas' : 'Tamanho'}</th><th class="num">Fichas geradas</th><th></th></tr></thead>
			<tbody>
				{#each shown as t (t.id)}
					<tr onclick={() => goto(`/ajustes/fichas/${t.id}`)}>
						<td><b>{t.name}</b>{#if !t.active}<span class="pill" style="margin-left:6px">Arquivado</span>{/if}{#if t.description}<div class="sec">{t.description}</div>{/if}</td>
						<td class="num">{kind === 'anamnesis' ? count(t) : `${t.body.length.toLocaleString('pt-BR')} letras`}</td>
						<td class="num">{t.uses}</td>
						<td style="text-align:right">{#if canEdit}<button class="btn sm ghost" onclick={(e) => dup(t, e)}><Icon name="copy" />Duplicar</button>{/if}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
	{#if archived}<label class="check" style="margin-top:12px"><input type="checkbox" bind:checked={showArchived} />Mostrar arquivados ({archived})</label>{/if}
</Page>
