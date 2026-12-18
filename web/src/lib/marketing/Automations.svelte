<script lang="ts">
	// Lembretes e automações de WhatsApp (MK-04, MK-05): liga/desliga, texto
	// com campos, quando sai e prévia.
	import { untrack } from 'svelte';
	import { ApiError, get, post, put } from '#lib/api/client.ts';
	import type { Automation, AutomationList } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Field from '#lib/ui/Field.svelte';
	import { UNIT_LABEL, preview } from './labels.ts';

	let { runSignal = 0 }: { runSignal?: number } = $props();
	const canEdit = $derived(session.can('marketing', 'edit'));
	const salon = $derived(session.me?.tenant.name ?? 'Salão');
	let data = $state<AutomationList | null>(null);
	let failed = $state(false);
	async function load() {
		try {
			data = await get<AutomationList>('/automations');
			failed = false;
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		load();
	});

	const service = $derived(data?.automations.filter((a) => !a.promotional) ?? []);
	const promo = $derived(data?.automations.filter((a) => a.promotional) ?? []);

	function when(a: Automation): string {
		const hour = a.uses_send_hour ? ` às ${a.send_hour}h` : '';
		switch (a.unit) {
			case 'hours_before':
				return `${a.offset_value} h antes do horário`;
			case 'hours_after':
				return `${a.offset_value} h depois do atendimento`;
			case 'days_after':
				return `${a.offset_value} ${a.offset_value === 1 ? 'dia' : 'dias'} depois${hour}`;
			case 'days_before':
				return `${a.offset_value} dias antes de vencer${hour}`;
			case 'days_without':
				return `Após ${a.offset_value} dias sem visita${hour}`;
			case 'every_days':
				return `A cada ${a.offset_value} dias${hour}`;
			default:
				return a.kind === 'birthday' ? `No dia${hour}` : a.kind === 'return' ? `No prazo do serviço${hour}` : `Depois da 1ª visita${hour}`;
		}
	}

	async function save(a: Automation, patch: Partial<Automation>) {
		const body = { enabled: a.enabled, template: a.template, offset_value: a.offset_value, send_hour: a.send_hour, version: a.version, ...patch };
		const r = await put<Automation>(`/automations/${a.kind}`, body);
		if (data) data.automations = data.automations.map((x) => (x.kind === r.kind ? r : x));
		return r;
	}
	async function toggle(a: Automation, on: boolean) {
		try {
			await save(a, { enabled: on });
			toasts.show(on ? `${a.label}: ligada` : `${a.label}: desligada`);
		} catch (x) {
			toasts.error(x);
			load();
		}
	}

	// Inspetor
	let cur = $state<Automation | null>(null);
	let f = $state({ enabled: false, template: '', offset_value: 0, send_hour: 10 });
	let err = $state('');
	let errField = $state('');
	let busy = $state(false);
	let ta = $state<HTMLTextAreaElement | null>(null);
	function open(a: Automation) {
		cur = a;
		f = { enabled: a.enabled, template: a.template, offset_value: a.offset_value, send_hour: a.send_hour };
		err = '';
		errField = '';
	}
	function insert(field: string) {
		const tag = `{${field}}`;
		if (!ta) {
			f.template += tag;
			return;
		}
		const s = ta.selectionStart ?? f.template.length;
		const e = ta.selectionEnd ?? s;
		f.template = f.template.slice(0, s) + tag + f.template.slice(e);
		queueMicrotask(() => {
			ta?.focus();
			ta?.setSelectionRange(s + tag.length, s + tag.length);
		});
	}
	async function submit() {
		if (!cur) return;
		busy = true;
		err = '';
		errField = '';
		try {
			cur = await save(cur, f);
			toasts.show('Automação salva');
			cur = null;
		} catch (x) {
			err = x instanceof ApiError ? x.message : 'Não foi possível salvar.';
			errField = x instanceof ApiError ? (x.field ?? '') : '';
		} finally {
			busy = false;
		}
	}
	const hours = Array.from({ length: 13 }, (_, i) => i + 8);

	// Rodar agora
	// Só reage a cliques novos (a aba pode ser remontada com o contador antigo).
	let seen = untrack(() => runSignal);
	$effect(() => {
		if (runSignal !== seen) {
			seen = runSignal;
			runNow();
		}
	});
	async function runNow() {
		try {
			const r = await post<{ queued: number; outside_hours: boolean }>('/automations/run', {});
			if (r.outside_hours) toasts.show('Fora do horário de envio (8h às 20h). As mensagens saem amanhã a partir das 8h.');
			else toasts.show(r.queued ? `${r.queued} ${r.queued === 1 ? 'mensagem entrou' : 'mensagens entraram'} na fila` : 'Nada para enviar agora');
			load();
		} catch (x) {
			toasts.error(x);
		}
	}
</script>

{#snippet row(a: Automation)}
	<div class="li au-row">
		<button class="grow au-open" onclick={() => open(a)}>
			<span class="au-t">{a.label}{#if a.promotional}<span class="tag" style="margin-left:8px">Promocional</span>{/if}</span>
			<small>{when(a)} · {a.sent_30d} {a.sent_30d === 1 ? 'enviada' : 'enviadas'} em 30 dias</small>
		</button>
		<input type="checkbox" class="sw" aria-label="Ligar {a.label}" checked={a.enabled} disabled={!canEdit} onchange={(e) => toggle(a, e.currentTarget.checked)} />
	</div>
{/snippet}

{#if failed}
	<Empty text="Não foi possível carregar as automações."><button class="btn" onclick={load}><Icon name="refresh" />Tentar de novo</button></Empty>
{:else if !data}
	<div class="skeleton" style="height:320px"></div>
{:else}
	{#if data.simulated}
		<div class="banner warn card" style="margin-bottom:16px;border-radius:12px" role="status">
			<Icon name="alert" />Nenhum WhatsApp conectado ainda: as mensagens são registradas como simuladas e aparecem na central de mensagens, mas não chegam às clientes.
		</div>
	{/if}
	<h2 class="cap au-h">Atendimento</h2>
	<p class="sec au-p">Avisos ligados ao que a cliente fez ou marcou. Saem para quem tem WhatsApp cadastrado e não recusou mensagens.</p>
	<div class="list card" style="margin-bottom:20px">
		{#each service as a (a.kind)}{@render row(a)}{/each}
	</div>
	<h2 class="cap au-h">Promoção e relacionamento</h2>
	<p class="sec au-p">Só vão para quem deu consentimento de marketing no cadastro (LGPD). Começam desligadas.</p>
	<div class="list card">
		{#each promo as a (a.kind)}{@render row(a)}{/each}
	</div>
{/if}

<Inspector open={!!cur} title={cur?.label ?? ''} subtitle={cur?.promotional ? 'Promocional · só com consentimento de marketing' : 'Mensagem de atendimento'} onclose={() => (cur = null)}>
	{#if cur}
		{@const a = cur}
		<p class="sec" style="margin:0">{a.help}</p>
		<label class="sw-row"><span>Ligada</span><input type="checkbox" class="sw" bind:checked={f.enabled} disabled={!canEdit} /></label>
		<Field label="Mensagem" id="au-t" error={errField === 'template' ? err : ''} help="Toque num campo para inserir no texto. Até 700 caracteres.">
			<textarea id="au-t" class="inp" rows="5" maxlength="700" bind:this={ta} bind:value={f.template} disabled={!canEdit}></textarea>
		</Field>
		{#if canEdit}
			<div class="au-fields">
				{#each a.fields as fld (fld)}<button type="button" class="btn sm" onclick={() => insert(fld)}>{`{${fld}}`}</button>{/each}
				{#if f.template !== a.default_template}<button type="button" class="btn sm" onclick={() => (f.template = a.default_template)}><Icon name="undo" />Texto padrão</button>{/if}
			</div>
		{/if}
		<div class="au-prev" aria-label="Prévia">
			<span class="cap">Prévia</span>
			<p>{preview(f.template, a.kind, salon)}</p>
		</div>
		<div class="grid2">
			{#if a.unit !== 'none'}
				<Field label="Quando" id="au-o" error={errField === 'offset_value' ? err : ''} help={UNIT_LABEL[a.unit]}>
					<input id="au-o" class="inp" type="number" min={a.offset_min} max={a.offset_max} bind:value={f.offset_value} disabled={!canEdit} />
				</Field>
			{/if}
			{#if a.uses_send_hour}
				<Field label="Hora do envio" id="au-h" error={errField === 'send_hour' ? err : ''}>
					<select id="au-h" class="inp" bind:value={f.send_hour} disabled={!canEdit}>
						{#each hours as h (h)}<option value={h}>{h}h</option>{/each}
					</select>
				</Field>
			{/if}
		</div>
		{#if err && !errField}<div class="banner err" role="alert">{err}</div>{/if}
		{#if canEdit}<div><button class="btn pri" disabled={busy} onclick={submit}><Icon name="check" />Salvar</button></div>{/if}
	{/if}
</Inspector>

<style>
	.au-row { gap: 12px; }
	.au-open { all: unset; cursor: pointer; display: grid; gap: 2px; min-width: 0; flex: 1; }
	.au-open:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; border-radius: 6px; }
	.au-t { font-weight: 500; }
	.au-open small { color: var(--text2); font-size: 12px; }
	.au-h { margin: 0 0 2px; }
	.au-p { margin: 0 0 10px; font-size: 13px; }
	.au-fields { display: flex; flex-wrap: wrap; gap: 6px; }
	.au-prev { background: var(--fill); border-radius: 12px; padding: 10px 14px; }
	.au-prev p { margin: 4px 0 0; white-space: pre-wrap; }
	.grid2 { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
</style>
