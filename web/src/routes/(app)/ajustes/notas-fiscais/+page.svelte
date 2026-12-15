<script lang="ts">
	// Notas fiscais (FN-09): dados do emissor para NFS-e (serviços) e NFC-e
	// (produtos). O envio passa pelo provedor fiscal; enquanto nenhum estiver
	// contratado, o sistema usa o modo simulado e as notas não valem.
	import { get, put } from '#lib/api/client.ts';
	import type { FiscalSettings, FiscalView } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	let v = $state<FiscalView | null>(null);
	let s = $state<(FiscalSettings & { iss: string }) | null>(null);
	let failed = $state(false);
	const form = new FormState();
	const canEdit = $derived(session.can('settings', 'edit'));

	function take(r: FiscalView) {
		v = r;
		s = { ...r.settings, csc: '', iss: r.settings.iss_bp ? String(r.settings.iss_bp / 100).replace('.', ',') : '' };
	}
	async function load() {
		try {
			take(await get<FiscalView>('/fiscal/settings'));
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		load();
	});

	async function save(e: Event) {
		e.preventDefault();
		if (!s) return;
		const { iss, ...rest } = s;
		const iss_bp = Math.round(Number((iss || '0').replace(',', '.')) * 100);
		const r = await form.run(() => put<FiscalView>('/fiscal/settings', { ...rest, iss_bp: Number.isFinite(iss_bp) ? iss_bp : -1 }), 'Dados fiscais salvos');
		if (r) take(r);
	}
</script>

<Page title="Notas fiscais" subtitle="Dados do emissor para NFS-e de serviços e NFC-e de produtos">
	{#if failed}
		<Empty text="Não foi possível carregar os dados fiscais. Verifique a conexão."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
	{:else if !v || !s}
		<div class="skeleton" style="height:320px"></div>
	{:else}
		<form class="settings-list" onsubmit={save}>
			<div class="card note" class:warn={v.simulated}>
				<Icon name={v.simulated ? 'alert' : 'check'} />
				<div>
					{#if v.simulated}
						<b>Modo simulado.</b> Nenhum provedor fiscal contratado ainda: as notas recebem número e XML de teste e <b>não têm valor fiscal</b>. Ao contratar o provedor, os mesmos dados passam a valer.
					{:else}
						Provedor: <b>{v.provider}</b>. Ambiente {s.environment === 'production' ? 'de produção' : 'de homologação (teste)'}.
					{/if}
					{#if v.missing_nfse.length}<div class="help">Para emitir NFS-e falta: {v.missing_nfse.join(', ')}.</div>{/if}
					{#if v.missing_nfce.length}<div class="help">Para emitir NFC-e falta: {v.missing_nfce.join(', ')}.</div>{/if}
				</div>
			</div>
			<fieldset disabled={!canEdit} style="border:0;padding:0;margin:0;display:grid;gap:14px">
				<div class="card" style="padding:20px;display:grid;gap:14px">
					<div class="hl">Emissor</div>
					<div class="grid3">
						<Field label="CNPJ" id="f_cnpj" error={form.errors.cnpj}><input class="inp" id="f_cnpj" inputmode="numeric" bind:value={s.cnpj} placeholder="00.000.000/0001-00" /></Field>
						<Field label="Inscrição municipal" id="f_im" error={form.errors.im} help="Exigida para NFS-e."><input class="inp" id="f_im" bind:value={s.im} /></Field>
						<Field label="Inscrição estadual" id="f_ie" error={form.errors.ie} help="Exigida para NFC-e."><input class="inp" id="f_ie" bind:value={s.ie} /></Field>
					</div>
					<div class="grid3">
						<Field label="Regime tributário" id="f_reg">
							<select class="inp" id="f_reg" bind:value={s.regime}>
								<option value="simples">Simples Nacional</option><option value="mei">MEI</option><option value="presumido">Lucro presumido</option><option value="real">Lucro real</option>
							</select>
						</Field>
						<Field label="Código do município (IBGE)" id="f_city" error={form.errors.city_code} help="7 dígitos. São Paulo: 3550308."><input class="inp" id="f_city" inputmode="numeric" maxlength="7" bind:value={s.city_code} /></Field>
						<Field label="Ambiente" id="f_env" help="Use homologação até o contador conferir as primeiras notas.">
							<select class="inp" id="f_env" bind:value={s.environment}><option value="homologation">Homologação (teste)</option><option value="production">Produção</option></select>
						</Field>
					</div>
				</div>
				<div class="card" style="padding:20px;display:grid;gap:14px">
					<div class="hl">NFS-e (serviços)</div>
					<div class="grid3">
						<Field label="Item da lista de serviços" id="f_svc" error={form.errors.service_code} help="Ex.: 06.01 (barbearia, cabeleireiros e manicure)."><input class="inp" id="f_svc" bind:value={s.service_code} placeholder="06.01" /></Field>
						<Field label="Alíquota do ISS (%)" id="f_iss" error={form.errors.iss_bp} help="Entre 2% e 5%, conforme a prefeitura."><input class="inp" id="f_iss" inputmode="decimal" bind:value={s.iss} placeholder="5" /></Field>
						<Field label="Série" id="f_ns" error={form.errors.nfse_series}><input class="inp" id="f_ns" bind:value={s.nfse_series} placeholder="1" /></Field>
					</div>
					<p class="help" style="margin:0">Serviços com código próprio no catálogo usam o código do serviço; os demais usam este.</p>
				</div>
				<div class="card" style="padding:20px;display:grid;gap:14px">
					<div class="hl">NFC-e (produtos)</div>
					<div class="grid3">
						<Field label="Série" id="f_cs" error={form.errors.nfce_series}><input class="inp" id="f_cs" bind:value={s.nfce_series} placeholder="1" /></Field>
						<Field label="ID do CSC" id="f_cid" error={form.errors.csc_id} help="Gerado no portal da Sefaz."><input class="inp" id="f_cid" bind:value={s.csc_id} placeholder="000001" /></Field>
						<Field label="CSC (código de segurança)" id="f_csc" error={form.errors.csc} help={v.has_csc ? 'Já cadastrado. Deixe em branco para manter.' : 'Gerado no portal da Sefaz.'}>
							<input class="inp" id="f_csc" type="password" autocomplete="off" bind:value={s.csc} placeholder={v.has_csc ? '••••••••' : ''} />
						</Field>
					</div>
					<p class="help" style="margin:0">O NCM e o CFOP de cada produto ficam no cadastro do produto, em Serviços e produtos.</p>
				</div>
				<div class="card" style="padding:4px 16px">
					<label class="sw-row"><span>Emitir sozinho ao fechar a comanda<small class="help" style="display:block">NFS-e para os serviços e NFC-e para os produtos. Se faltar um dado, a comanda fecha normalmente e a nota fica para emitir na mão.</small></span><input type="checkbox" class="sw" bind:checked={s.auto_issue} /></label>
				</div>
			</fieldset>
			{#if canEdit}<div><button class="btn pri" disabled={form.busy}>Salvar</button></div>{:else}<p class="help">Só quem pode editar as configurações altera estes dados.</p>{/if}
		</form>
	{/if}
</Page>

<style>
	.note { padding: 14px 16px; display: flex; gap: 12px; align-items: flex-start; }
	.note.warn { box-shadow: inset 3px 0 0 var(--st-agu); }
	.note .help { margin-top: 4px; }
</style>
