<script lang="ts">
	import { get, put } from '#lib/api/client.ts';
	import type { Company } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Field from '#lib/ui/Field.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	let c = $state<Company | null>(null);
	const form = new FormState();
	const canEdit = $derived(session.can('settings', 'special'));

	$effect(() => { get<Company>('/settings/company').then((r) => (c = r)); });

	async function lookupCep() {
		const cep = (c?.address.cep ?? '').replace(/\D/g, '');
		if (cep.length !== 8 || !c) return;
		try {
			const r = await fetch(`https://viacep.com.br/ws/${cep}/json/`).then((x) => x.json());
			if (!r.erro) c.address = { ...c.address, street: r.logradouro, district: r.bairro, city: r.localidade, state: r.uf };
		} catch { /* sem internet: preenche à mão */ }
	}

	async function save(e: Event) {
		e.preventDefault();
		if (!c) return;
		const r = await form.run(() => put<Company>('/settings/company', c), 'Dados salvos');
		if (r) {
			c = r;
			if (session.me) session.me.tenant = r;
		}
	}
</script>

<Page title="Dados da empresa" subtitle="Aparecem nos recibos, na página do salão e nas notas">
	{#if c}
		<form class="settings-list" onsubmit={save}>
			<fieldset disabled={!canEdit} style="border:0;padding:0;margin:0;display:grid;gap:14px">
				<div class="card" style="padding:20px;display:grid;gap:14px">
					<Field label="Nome do salão" id="c_name" error={form.errors.name}><input class="inp" id="c_name" required bind:value={c.name} /></Field>
					<div class="grid2">
						<Field label="Razão social" id="c_legal"><input class="inp" id="c_legal" bind:value={c.legal_name} /></Field>
						<Field label="CNPJ ou CPF" id="c_doc" error={form.errors.document}><input class="inp" id="c_doc" inputmode="numeric" bind:value={c.document} /></Field>
						<Field label="Telefone" id="c_phone"><input class="inp" id="c_phone" inputmode="tel" bind:value={c.phone} /></Field>
						<Field label="E-mail" id="c_email"><input class="inp" id="c_email" type="email" bind:value={c.email} /></Field>
					</div>
				</div>
				<div class="card" style="padding:20px;display:grid;gap:14px">
					<div class="hl">Endereço</div>
					<div class="grid3">
						<Field label="CEP" id="c_cep" help="Preenche o resto sozinho."><input class="inp" id="c_cep" inputmode="numeric" bind:value={c.address.cep} onblur={lookupCep} /></Field>
						<Field label="Número" id="c_num"><input class="inp" id="c_num" bind:value={c.address.number} /></Field>
						<Field label="Complemento" id="c_comp"><input class="inp" id="c_comp" bind:value={c.address.complement} /></Field>
					</div>
					<Field label="Rua" id="c_street"><input class="inp" id="c_street" bind:value={c.address.street} /></Field>
					<div class="grid3">
						<Field label="Bairro" id="c_district"><input class="inp" id="c_district" bind:value={c.address.district} /></Field>
						<Field label="Cidade" id="c_city"><input class="inp" id="c_city" bind:value={c.address.city} /></Field>
						<Field label="UF" id="c_state"><input class="inp" id="c_state" maxlength="2" bind:value={c.address.state} /></Field>
					</div>
				</div>
				<div class="card" style="padding:20px;display:grid;gap:14px">
					<div class="hl">Região e aparência padrão</div>
					<div class="grid3">
						<Field label="Moeda" id="c_cur"><select class="inp" id="c_cur" bind:value={c.currency}><option value="BRL">Real (R$)</option></select></Field>
						<Field label="País" id="c_country"><select class="inp" id="c_country" bind:value={c.country}><option value="BR">Brasil</option></select></Field>
						<Field label="Idioma" id="c_locale"><select class="inp" id="c_locale" bind:value={c.locale}><option value="pt-BR">Português (Brasil)</option></select></Field>
					</div>
					<div class="grid3">
						<Field label="Fuso horário" id="c_tz"><select class="inp" id="c_tz" bind:value={c.timezone}>
							{#each ['America/Sao_Paulo', 'America/Manaus', 'America/Cuiaba', 'America/Belem', 'America/Fortaleza', 'America/Recife', 'America/Bahia', 'America/Porto_Velho', 'America/Rio_Branco', 'America/Noronha'] as tz (tz)}<option value={tz}>{tz.replace('America/', '').replace('_', ' ')}</option>{/each}
						</select></Field>
						<Field label="Tema padrão" id="c_theme"><select class="inp" id="c_theme" bind:value={c.default_theme}><option value="auto">Sistema</option><option value="light">Claro</option><option value="dark">Escuro</option></select></Field>
						<Field label="Densidade padrão" id="c_dens"><select class="inp" id="c_dens" bind:value={c.default_density}><option value="comfortable">Confortável</option><option value="compact">Compacto</option></select></Field>
					</div>
					<Field label="Cor da página pública" id="c_accent" error={form.errors.accent_color} help="Cada salão pode usar a própria cor na página de agendamento.">
						<input class="inp" id="c_accent" type="color" bind:value={c.accent_color} style="height:40px;padding:4px;max-width:120px" />
					</Field>
				</div>
			</fieldset>
			{#if canEdit}<div class="cta"><button class="btn pri lg" disabled={form.busy}>Salvar alterações</button></div>
			{:else}<p class="help-box">Só quem tem a permissão especial de Configurações altera estes dados.</p>{/if}
		</form>
	{:else}
		<div class="skeleton" style="height:240px;max-width:760px"></div>
	{/if}
</Page>
