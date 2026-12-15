<script lang="ts">
	// Construtor de modelo (AN-01 anamnese, AN-03 documento). À esquerda as
	// perguntas ou o texto; à direita a prévia como a cliente vai ver.
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { get, post, put } from '#lib/api/client.ts';
	import type { FieldKind, FormAnswer, FormField, FormTemplate, FormVariable } from '#lib/api/types.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import { toasts } from '#lib/stores/toast.svelte.ts';
	import { dialog } from '#lib/stores/dialog.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Empty from '#lib/ui/Empty.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import FormFields from '#lib/forms/FormFields.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	type Draft = { name: string; description: string; fields: FormField[]; body: string; active: boolean };
	const pid = $derived(page.params.id ?? '');
	const isNew = $derived(pid.startsWith('novo-'));
	let kind = $state<'anamnesis' | 'document'>('anamnesis');
	let t = $state<FormTemplate | null>(null);
	let d = $state<Draft | null>(null);
	let saved = $state('');
	let failed = $state(false);
	let vars = $state<FormVariable[]>([]);
	let preview = $state<{ text: string; missing: string[] } | null>(null);
	let previewAnswers = $state<Record<string, FormAnswer>>({});
	let bodyEl = $state<HTMLTextAreaElement>();
	const form = new FormState();
	const canEdit = $derived(session.can('settings', 'edit'));
	const dirty = $derived(!!d && JSON.stringify($state.snapshot(d)) !== saved);

	const KINDS: [FieldKind, string, string][] = [
		['yes_no', 'Sim ou não', 'check'],
		['choice', 'Múltipla escolha', 'list'],
		['text', 'Texto curto', 'pen'],
		['long_text', 'Texto longo', 'file'],
		['date', 'Data', 'cal'],
		['section', 'Título de seção', 'menu']
	];
	const LABEL = Object.fromEntries(KINDS.map(([k, l]) => [k, l])) as Record<FieldKind, string>;

	function newId() {
		return Math.random().toString(36).slice(2, 8);
	}
	function blankField(k: FieldKind): FormField {
		return { id: newId(), kind: k, label: '', help: '', required: k !== 'section' && k !== 'long_text', options: k === 'choice' ? ['', ''] : [], multiple: false, detail_on_yes: false, alert: false };
	}
	function take(x: FormTemplate) {
		t = x;
		kind = x.kind;
		d = { name: x.name, description: x.description, fields: structuredClone($state.snapshot(x.fields)), body: x.body, active: x.active };
		saved = JSON.stringify($state.snapshot(d));
	}
	async function load() {
		failed = false;
		try {
			vars = await get<FormVariable[]>('/form-templates/variables');
			if (isNew) {
				kind = pid === 'novo-documento' ? 'document' : 'anamnesis';
				t = null;
				d = kind === 'anamnesis'
					? { name: '', description: '', fields: [blankField('yes_no')], body: '', active: true }
					: { name: '', description: '', fields: [], body: 'TERMO DE AUTORIZAÇÃO\n\nEu, {cliente}, CPF {cpf}, autorizo o {salao} a realizar o procedimento {servico}.\n\n{cidade}, {data}.', active: true };
				saved = '';
			} else {
				const list = await get<FormTemplate[]>('/form-templates');
				const x = list.find((y) => y.id === pid);
				if (!x) throw new Error('não achou');
				take(x);
			}
		} catch {
			failed = true;
		}
	}
	$effect(() => {
		void pid;
		load();
	});

	// Prévia do documento com dados de exemplo (atrasada para não chamar a cada letra).
	let timer: ReturnType<typeof setTimeout> | undefined;
	$effect(() => {
		if (kind !== 'document' || !d) return;
		const body = d.body;
		clearTimeout(timer);
		timer = setTimeout(async () => {
			try {
				preview = await post<{ text: string; missing: string[] }>('/form-templates/preview', { body });
			} catch {
				preview = null;
			}
		}, 400);
	});

	function add(k: FieldKind) {
		d!.fields.push(blankField(k));
		setTimeout(() => document.querySelector<HTMLInputElement>(`#lbl-${d!.fields.at(-1)!.id}`)?.focus(), 30);
	}
	function move(i: number, dir: -1 | 1) {
		const f = d!.fields;
		const j = i + dir;
		if (j < 0 || j >= f.length) return;
		[f[i], f[j]] = [f[j]!, f[i]!];
	}
	function remove(i: number) {
		d!.fields.splice(i, 1);
	}
	function insertVar(k: string) {
		if (!d) return;
		const el = bodyEl;
		const tok = `{${k}}`;
		if (!el) {
			d.body += tok;
			return;
		}
		const s = el.selectionStart ?? d.body.length;
		const e = el.selectionEnd ?? s;
		d.body = d.body.slice(0, s) + tok + d.body.slice(e);
		setTimeout(() => {
			el.focus();
			el.selectionStart = el.selectionEnd = s + tok.length;
		}, 0);
	}

	async function save(e?: Event) {
		e?.preventDefault();
		if (!d) return;
		const body = { ...$state.snapshot(d), kind, fields: d.fields.map((f) => ({ ...f, options: f.options.filter((o) => o.trim()) })), version: t?.version ?? 0 };
		const r = t
			? await form.run(() => put<FormTemplate>(`/form-templates/${t!.id}`, body), 'Modelo salvo')
			: await form.run(() => post<FormTemplate>('/form-templates', body), 'Modelo criado');
		if (r) {
			take(r);
			if (isNew) goto(`/ajustes/fichas/${r.id}`, { replaceState: true });
		}
	}
	async function archive() {
		if (!d || !t) return;
		if (d.active && !(await dialog.confirm('Arquivar este modelo?', 'Some da lista de envio. As fichas já geradas continuam guardadas.', 'Arquivar'))) return;
		d.active = !d.active;
		await save();
	}
	const answerable = $derived(d ? d.fields.filter((f) => f.kind !== 'section').length : 0);
	const VAR_RE = /\{([a-z_]+)\}/g;
	const unknown = $derived(d ? [...d.body.matchAll(VAR_RE)].map((m) => m[1]!).filter((v) => !vars.some((x) => x.key === v)) : []);
</script>

<Page title={isNew ? (kind === 'anamnesis' ? 'Nova anamnese' : 'Novo documento') : (t?.name ?? 'Modelo')} subtitle={kind === 'anamnesis' ? `Anamnese · ${answerable} ${answerable === 1 ? 'pergunta' : 'perguntas'}` : 'Termo ou documento com variáveis'}>
	{#snippet actions()}
		<a class="btn ghost" href="/ajustes/fichas"><Icon name="l" />Modelos</a>
		<span class="sp"></span>
		{#if dirty}<span class="help">Alterações não salvas</span>{/if}
		{#if t && canEdit}<button class="btn" onclick={archive} disabled={form.busy}>{d?.active ? 'Arquivar' : 'Reativar'}</button>{/if}
		{#if canEdit}<button class="btn pri" onclick={save} disabled={form.busy || !d}>{form.busy ? 'Salvando…' : 'Salvar'}</button>{/if}
	{/snippet}

	{#if failed}
		<Empty text="Não foi possível abrir o modelo. Ele pode ter sido removido ou a conexão caiu."><a class="btn" href="/ajustes/fichas">Voltar aos modelos</a></Empty>
	{:else if !d}
		<div class="skeleton" style="height:360px"></div>
	{:else}
		<div class="builder">
			<form class="stack" onsubmit={save}>
				<fieldset disabled={!canEdit} class="stack" style="border:0;padding:0;margin:0">
					<div class="card" style="padding:16px;display:grid;gap:12px">
						<Field label="Nome do modelo" id="t-name" error={form.errors.name}><input id="t-name" class="inp" maxlength="80" bind:value={d.name} placeholder={kind === 'anamnesis' ? 'Ex.: Anamnese de sobrancelha' : 'Ex.: Termo de autorização de imagem'} /></Field>
						<Field label="Descrição" id="t-desc" error={form.errors.description} help="Aparece só para a equipe, na hora de escolher."><input id="t-desc" class="inp" maxlength="200" bind:value={d.description} /></Field>
					</div>

					{#if kind === 'anamnesis'}
						{#if form.errors.fields}<div class="banner err" role="alert">{form.errors.fields}</div>{/if}
						{#each d.fields as f, i (f.id)}
							<section class="card q" aria-label="Item {i + 1}">
								<header class="row-flex">
									<span class="num-badge">{i + 1}</span>
									<select class="inp sm" aria-label="Tipo do item {i + 1}" bind:value={f.kind} onchange={() => { if (f.kind === 'choice' && f.options.length < 2) f.options = ['', '']; if (f.kind === 'section') f.required = false; }}>
										{#each KINDS as [k, l] (k)}<option value={k}>{l}</option>{/each}
									</select>
									<span class="grow"></span>
									<button type="button" class="btn sm ghost" aria-label="Subir item {i + 1}" disabled={i === 0} onclick={() => move(i, -1)}><Icon name="up" /></button>
									<button type="button" class="btn sm ghost" aria-label="Descer item {i + 1}" disabled={i === d.fields.length - 1} onclick={() => move(i, 1)}><Icon name="down" /></button>
									<button type="button" class="btn sm ghost" aria-label="Remover item {i + 1}" onclick={() => remove(i)}><Icon name="trash" /></button>
								</header>
								<Field label={f.kind === 'section' ? 'Título' : 'Pergunta'} id="lbl-{f.id}"><input id="lbl-{f.id}" class="inp" maxlength="200" bind:value={f.label} placeholder={f.kind === 'yes_no' ? 'Ex.: Tem alergia a algum produto?' : ''} /></Field>
								<Field label="Texto de apoio" id="hlp-{f.id}" help="Opcional. Explica a pergunta para a cliente."><input id="hlp-{f.id}" class="inp" maxlength="300" bind:value={f.help} /></Field>
								{#if f.kind === 'choice'}
									<div class="field">
										<span class="lbl">Opções</span>
										{#each f.options as _, oi (oi)}
											<div class="row-flex" style="flex-wrap:nowrap"><input class="inp" style="flex:1;min-width:0" aria-label="Opção {oi + 1}" maxlength="100" bind:value={f.options[oi]} /><button type="button" class="btn sm ghost" aria-label="Remover opção {oi + 1}" disabled={f.options.length <= 2} onclick={() => f.options.splice(oi, 1)}><Icon name="x" /></button></div>
										{/each}
										{#if f.options.length < 20}<button type="button" class="btn sm" style="justify-self:start" onclick={() => f.options.push('')}><Icon name="plus" />Opção</button>{/if}
									</div>
								{/if}
								{#if f.kind !== 'section'}
									<div class="flags">
										<label class="check"><input type="checkbox" bind:checked={f.required} />Obrigatória</label>
										{#if f.kind === 'choice'}<label class="check"><input type="checkbox" bind:checked={f.multiple} />Aceita mais de uma</label>{/if}
										{#if f.kind === 'yes_no'}<label class="check"><input type="checkbox" bind:checked={f.detail_on_yes} />Pedir detalhe no "sim"</label>{/if}
										{#if f.kind === 'yes_no' || f.kind === 'choice'}<label class="check"><input type="checkbox" bind:checked={f.alert} />Alerta para a profissional</label>{/if}
									</div>
								{/if}
							</section>
						{/each}
						<div class="card add">
							<span class="help">Adicionar:</span>
							{#each KINDS as [k, l, ic] (k)}<button type="button" class="btn sm" onclick={() => add(k)}><Icon name={ic} />{l}</button>{/each}
						</div>
					{:else}
						<div class="card" style="padding:16px;display:grid;gap:10px">
							<Field label="Texto do documento" id="t-body" error={form.errors.body ?? (unknown.length ? `Variável desconhecida: {${unknown[0]}}` : '')}>
								<textarea id="t-body" class="inp mono" rows="18" maxlength="20000" bind:this={bodyEl} bind:value={d.body}></textarea>
							</Field>
							<div>
								<span class="help">Clique para inserir no ponto do cursor:</span>
								<div class="chips">{#each vars as v (v.key)}<button type="button" class="chip" title={v.label} onclick={() => insertVar(v.key)}>{'{'}{v.key}{'}'}</button>{/each}</div>
							</div>
						</div>
					{/if}
				</fieldset>
			</form>

			<aside class="pv">
				<div class="lh">Prévia para a cliente</div>
				<div class="card phone">
					<p class="cap">{session.me?.tenant.name}</p>
					<h2 style="margin:0 0 10px;font-size:20px">{d.name || 'Sem nome'}</h2>
					{#if kind === 'anamnesis'}
						{#if answerable}<FormFields fields={d.fields.filter((f) => f.label.trim()).map((f) => ({ ...f, options: [...new Set(f.options.map((o) => o.trim()).filter(Boolean))] }))} bind:answers={previewAnswers} />{:else}<p class="help">Adicione perguntas para ver a prévia.</p>{/if}
					{:else if preview}
						{#if preview.missing.length}<div class="banner warn" role="status" style="margin-bottom:8px">Sem dado no cadastro do salão para: {preview.missing.map((m) => `{${m}}`).join(', ')}. Sai uma linha em branco.</div>{/if}
						<article class="doc">{preview.text}</article>
						<p class="help">Prévia com uma cliente de exemplo.</p>
					{:else}
						<p class="help">Escreva pelo menos 20 letras para ver a prévia.</p>
					{/if}
					<div class="sig-ph">Assinatura da cliente</div>
				</div>
			</aside>
		</div>
	{/if}
</Page>

<style>
	.builder { display: grid; grid-template-columns: minmax(0, 1fr) 380px; gap: 20px; align-items: start; }
	@media (max-width: 1100px) { .builder { grid-template-columns: 1fr; } }
	.q { padding: 14px; display: grid; gap: 10px; }
	.num-badge { width: 26px; height: 26px; border-radius: 50%; display: grid; place-items: center; background: var(--fill2); font-size: 12px; font-weight: 600; flex: none; }
	.inp.sm { width: auto; height: 34px; }
	.flags { display: flex; flex-wrap: wrap; gap: 6px 16px; }
	.field { display: grid; gap: 6px; }
	.lbl { font-size: 13px; color: var(--text2); }
	.add { padding: 12px; display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
	.chips { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 6px; }
	.chip { border: 1px solid var(--sep); background: var(--bg); color: var(--text); border-radius: 14px; padding: 4px 10px; font: 12px ui-monospace, SFMono-Regular, Menlo, monospace; cursor: pointer; }
	.chip:hover { border-color: var(--accent); }
	.mono { font: 13px/1.55 ui-monospace, SFMono-Regular, Menlo, monospace; }
	.pv { position: sticky; top: calc(var(--barH, 56px) + 12px); display: grid; gap: 8px; }
	.phone { padding: 18px; max-height: calc(100vh - 160px); overflow: auto; }
	.doc { white-space: pre-wrap; font-size: 13px; line-height: 1.6; }
	.sig-ph { margin-top: 14px; border: 1px dashed var(--sep); border-radius: 10px; height: 64px; display: grid; place-items: end start; padding: 6px 10px; color: var(--text2); font-size: 12px; }
</style>
