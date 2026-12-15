<script lang="ts">
	// App Recepção (V2): impressora térmica, gaveta e maquininha deste computador.
	import { devices, type AgentConfig, type Paper } from '#lib/stores/devices.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Seg from '#lib/ui/Seg.svelte';

	type Kind = 'none' | 'network' | 'device' | 'memory';
	let kind = $state<Kind>('none');
	let address = $state('');
	let path = $state('');
	let paper = $state<Paper>('80');
	let drawerOnCash = $state(true);
	let printOnBill = $state(false);
	let terminal = $state<'none' | 'simulated'>('none');
	let busy = $state(false);
	let error = $state('');

	async function load() {
		const s = await devices.probe();
		if (!s) return;
		const p = s.config.printer;
		kind = p.kind;
		if (p.kind === 'network') address = p.address;
		if (p.kind === 'device') path = p.path;
		if (p.kind !== 'none') paper = p.paper;
		drawerOnCash = s.config.drawer_on_cash;
		printOnBill = s.config.print_on_bill;
		terminal = s.config.terminal;
	}
	$effect(() => { load(); });

	function config(): AgentConfig {
		const printer =
			kind === 'network' ? { kind, address, paper } : kind === 'device' ? { kind, path, paper } : kind === 'memory' ? { kind, paper } : { kind: 'none' as const };
		return { printer, drawer_on_cash: drawerOnCash, print_on_bill: printOnBill, terminal, allowed_origins: devices.status?.config.allowed_origins ?? [] };
	}
	async function save(e: Event) {
		e.preventDefault();
		busy = true;
		error = '';
		try {
			await devices.saveConfig(config());
			toasts.show('Ajustes do App Recepção salvos neste computador');
		} catch (x) {
			error = x instanceof Error ? x.message : 'Não foi possível salvar.';
		} finally {
			busy = false;
		}
	}
	let preview = $state<string | null>(null);
	async function loadPreview() {
		preview = (await devices.spool().catch(() => null))?.last ?? null;
	}
	$effect(() => { if (devices.status?.config.printer.kind === 'memory') loadPreview(); });
	async function test() {
		try {
			await devices.testPrint();
			toasts.show('Página de teste enviada');
			if (kind === 'memory') await loadPreview();
		} catch (x) {
			toasts.error(x instanceof Error ? x.message : 'A impressora não respondeu.');
		}
	}
</script>

<Page title="App Recepção" subtitle="Impressora térmica, gaveta e maquininha deste computador">
	{#if !devices.checked}
		<div class="skeleton" style="height:200px"></div>
	{:else if !devices.status}
		<div class="card" style="padding:20px;display:grid;gap:12px;max-width:720px">
			<div style="display:flex;gap:12px;align-items:center"><span class="ico"><Icon name="print" /></span><b>O App Recepção não está aberto neste computador</b></div>
			<p class="sec" style="margin:0">Com ele, o recibo sai na impressora térmica ao faturar, a gaveta abre sozinha no pagamento em dinheiro e o valor vai direto para a maquininha. Sem ele, tudo continua funcionando pelo navegador.</p>
			<ol class="sec" style="margin:0;padding-left:20px;display:grid;gap:4px">
				<li>Instale o App Recepção (Windows, macOS ou Linux) no computador do balcão.</li>
				<li>Ligue a impressora na rede ou no USB e abra o app.</li>
				<li>Volte a esta tela para escolher a impressora e testar.</li>
			</ol>
			<div><button class="btn" onclick={load}><Icon name="refresh" />Procurar de novo</button></div>
		</div>
	{:else}
		<form class="settings-list" onsubmit={save} style="max-width:720px">
			<div class="note" role="status"><Icon name="check" /> App Recepção {devices.status.version} conectado{devices.status.terminal ? ` · ${devices.status.terminal}` : ''}. Os ajustes ficam guardados neste computador.</div>
			<div>
				<div class="lh">Impressora térmica</div>
				<div class="card" style="padding:16px;display:grid;gap:14px">
					<Field label="Conexão" id="pr_kind">
						<select class="inp" id="pr_kind" bind:value={kind}>
							<option value="none">Sem impressora</option>
							<option value="network">Rede (Ethernet ou Wi-Fi)</option>
							<option value="device">USB ou serial</option>
							<option value="memory">Demonstração (não imprime)</option>
						</select>
					</Field>
					{#if kind === 'network'}
						<Field label="Endereço da impressora" id="pr_addr" help="IP da impressora; a porta 9100 é a padrão. Ex.: 192.168.0.50"><input class="inp" id="pr_addr" required bind:value={address} placeholder="192.168.0.50" /></Field>
					{:else if kind === 'device'}
						<Field label="Porta" id="pr_path" help="Windows: COM3 ou o compartilhamento \\COMPUTADOR\Impressora. Linux: /dev/usb/lp0."><input class="inp" id="pr_path" required bind:value={path} placeholder="COM3" /></Field>
					{/if}
					{#if kind !== 'none'}
						<div class="row-flex" style="justify-content:space-between"><span>Largura do papel</span><Seg label="Papel" bind:value={paper} options={[['58', '58 mm'], ['80', '80 mm']]} /></div>
						<label class="sw-row"><span>Imprimir o recibo ao faturar</span><input type="checkbox" class="sw" bind:checked={printOnBill} /></label>
						<label class="sw-row"><span>Abrir a gaveta no pagamento em dinheiro<br /><span class="sec">A gaveta fica ligada na impressora</span></span><input type="checkbox" class="sw" bind:checked={drawerOnCash} /></label>
					{/if}
				</div>
			</div>
			<div>
				<div class="lh">Maquininha</div>
				<div class="card" style="padding:16px;display:grid;gap:10px">
					<Field label="Maquininha integrada" id="tm_kind" help="Com a maquininha integrada, o valor e as parcelas vão direto do Mayas e o NSU fica no pagamento para a conciliação.">
						<select class="inp" id="tm_kind" bind:value={terminal}>
							<option value="none">Nenhuma (digitar o valor na maquininha)</option>
							<option value="simulated">Simulada (treino da equipe)</option>
						</select>
					</Field>
					{#if terminal === 'simulated'}<p class="sec" style="margin:0">Na simulada, valores terminados em 13 centavos são recusados, para treinar o que fazer quando o cartão não passa.</p>{/if}
				</div>
			</div>
			{#if error}<div class="banner err" role="alert">{error}</div>{/if}
			<div class="row-flex" style="gap:8px">
				<button class="btn pri" disabled={busy}>{busy ? 'Salvando…' : 'Salvar'}</button>
				{#if devices.printer}<button type="button" class="btn" onclick={test}><Icon name="print" />Imprimir teste</button>{/if}
			</div>
		</form>
		{#if devices.status.config.printer.kind === 'memory'}
			<div style="max-width:720px;margin-top:20px">
				<div class="lh" style="display:flex;justify-content:space-between;align-items:center">Última impressão (demonstração)<button class="btn sm" onclick={loadPreview}><Icon name="refresh" />Atualizar</button></div>
				{#if preview}
					<pre class="paper" class:w58={devices.status.paper === '58'} aria-label="Prévia do recibo">{preview}</pre>
				{:else}
					<p class="sec">Nada impresso ainda. Fature uma comanda ou use "Imprimir teste".</p>
				{/if}
			</div>
		{/if}
	{/if}
</Page>

<style>
	.paper { font: 13px/1.35 ui-monospace, 'SF Mono', Menlo, Consolas, monospace; background: #fffef8; color: #222; width: calc(48ch + 30px); padding: 16px 14px; margin: 0; white-space: pre-wrap; box-shadow: 0 1px 0 var(--sep), 0 8px 24px rgba(0, 0, 0, 0.08); border-radius: 4px; }
	.paper.w58 { width: calc(32ch + 30px); }
</style>
