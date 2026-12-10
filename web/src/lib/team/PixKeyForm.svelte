<script lang="ts">
	// Chave Pix da profissional para o repasse das comissões (CO-07).
	import { ApiError, del, get, put } from '#lib/api/client.ts';
	import type { PixKeyType, PixKeyView } from '#lib/api/types.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dateTimeBR } from '#lib/format.ts';
	import Field from '#lib/ui/Field.svelte';
	import Icon from '#lib/ui/Icon.svelte';

	let { professionalId, self = false }: { professionalId: string; self?: boolean } = $props();

	let cur = $state<PixKeyView | null>(null);
	let loaded = $state(false);
	let failed = $state(false);
	let editing = $state(false);
	let f = $state<{ key_type: PixKeyType; key: string; holder_name: string }>({ key_type: 'cpf', key: '', holder_name: '' });
	let errs = $state<Record<string, string>>({});
	let busy = $state(false);

	$effect(() => {
		const id = professionalId;
		loaded = false;
		failed = false;
		editing = false;
		get<PixKeyView | null>(`/team/professionals/${id}/pix-key`)
			.then((k) => {
				cur = k;
				editing = !k;
				if (k) f = { key_type: k.key_type, key: k.key ?? '', holder_name: k.holder_name };
			})
			.catch(() => (failed = true))
			.finally(() => (loaded = true));
	});

	const PH: Record<PixKeyType, string> = { cpf: '000.000.000-00', cnpj: '00.000.000/0000-00', email: 'nome@email.com', phone: '(11) 98765-4321', random: '123e4567-e89b-12d3-a456-426614174000' };
	async function save() {
		busy = true;
		errs = {};
		try {
			cur = await put<PixKeyView>(`/team/professionals/${professionalId}/pix-key`, f);
			f.key = cur.key ?? f.key;
			editing = false;
			toasts.show('Chave Pix salva');
		} catch (x) {
			if (x instanceof ApiError && x.field) errs = { [x.field]: x.message };
			else errs = { form: x instanceof ApiError ? x.message : 'Não foi possível salvar.' };
		} finally {
			busy = false;
		}
	}
	async function remove() {
		busy = true;
		try {
			await del(`/team/professionals/${professionalId}/pix-key`);
			cur = null;
			editing = true;
			f = { key_type: 'cpf', key: '', holder_name: '' };
			toasts.show('Chave Pix removida');
		} catch (x) {
			toasts.error(x);
		} finally {
			busy = false;
		}
	}
</script>

<section class="stack" aria-label="Chave Pix para repasse">
	{#if !loaded}
		<div class="skeleton" style="height:120px"></div>
	{:else if failed}
		<div class="banner err" role="alert">Não foi possível carregar a chave Pix.</div>
	{:else if cur && !editing}
		<div class="list card">
			<div class="li">
				<Icon name="pix" />
				<div class="grow">{cur.key_type_label}: {cur.key ?? cur.masked}<small>{cur.holder_name ? `${cur.holder_name} · ` : ''}alterada em {dateTimeBR(cur.updated_at)}</small></div>
				<button type="button" class="btn ghost" onclick={() => (editing = true)}>Trocar</button>
			</div>
		</div>
		<p class="help">As comissões pagas por Pix saem para esta chave. {self ? 'Se trocar, o salão é avisado.' : 'Se a chave mudar, a profissional recebe um aviso no WhatsApp.'}</p>
	{:else}
		<div class="grid2">
			<Field label="Tipo da chave" id="pk-t">
				<select id="pk-t" class="inp" bind:value={f.key_type}>
					<option value="cpf">CPF</option><option value="cnpj">CNPJ</option><option value="phone">Celular</option><option value="email">E-mail</option><option value="random">Chave aleatória</option>
				</select>
			</Field>
			<Field label="Chave" id="pk-k" error={errs.key}><input id="pk-k" class="inp" bind:value={f.key} placeholder={PH[f.key_type]} autocomplete="off" /></Field>
		</div>
		<Field label="Nome do titular (opcional)" id="pk-h" error={errs.holder_name} help="Ajuda a conferir antes de enviar."><input id="pk-h" class="inp" maxlength="120" bind:value={f.holder_name} /></Field>
		{#if errs.form}<div class="banner err" role="alert">{errs.form}</div>{/if}
		<div class="row-flex">
			<button type="button" class="btn pri" disabled={busy || !f.key.trim()} onclick={save}>Salvar chave Pix</button>
			{#if cur}<button type="button" class="btn" onclick={() => (editing = false)}>Cancelar</button>{/if}
			{#if cur}<button type="button" class="btn ghost neg" disabled={busy} onclick={remove}>Remover</button>{/if}
		</div>
		{#if !cur}<p class="help">Sem chave, o repasse dessa profissional não entra no lote de Pix (dá para registrar o pagamento à mão).</p>{/if}
	{/if}
</section>
