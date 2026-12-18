<script lang="ts">
	// Perguntas de uma anamnese para responder: usado na página da cliente
	// (link) e na prévia do construtor. Cada pergunta tem o rótulo visível,
	// e obrigatórias são marcadas com texto, não só com cor.
	import type { FormAnswer, FormField } from '#lib/api/types.ts';

	let {
		fields,
		answers = $bindable({}),
		invalid = '',
		disabled = false
	}: { fields: FormField[]; answers?: Record<string, FormAnswer>; invalid?: string; disabled?: boolean } = $props();

	// Leitura sem tocar no estado (render); escrita só em eventos.
	const EMPTY: FormAnswer = {};
	function a(id: string): FormAnswer {
		return answers[id] ?? EMPTY;
	}
	function set(id: string, patch: FormAnswer) {
		answers[id] = { ...(answers[id] ?? {}), ...patch };
	}
	function toggle(f: FormField, o: string) {
		const cur = a(f.id).choices ?? [];
		set(f.id, { choices: f.multiple ? (cur.includes(o) ? cur.filter((c) => c !== o) : [...cur, o]) : cur.includes(o) ? [] : [o] });
	}
</script>

<div class="ff">
	{#each fields as f, i (f.id)}
		{#if f.kind === 'section'}
			<div class="ff-sec">
				<h2>{f.label}</h2>
				{#if f.help}<p>{f.help}</p>{/if}
			</div>
		{:else}
			<fieldset class="ff-q" class:bad={invalid === f.id} id="q-{f.id}" {disabled}>
				<legend>{f.label}{#if f.required}<span class="req">(obrigatória)</span>{/if}</legend>
				{#if f.help}<p class="help">{f.help}</p>{/if}
				{#if invalid === f.id}<p class="ff-err" role="alert">Responda esta pergunta para continuar.</p>{/if}
				{#if f.kind === 'text'}
					<input class="inp" aria-label={f.label} maxlength="300" value={a(f.id).text ?? ''} oninput={(e) => set(f.id, { text: e.currentTarget.value })} />
				{:else if f.kind === 'long_text'}
					<textarea class="inp" aria-label={f.label} rows="3" maxlength="2000" value={a(f.id).text ?? ''} oninput={(e) => set(f.id, { text: e.currentTarget.value })}></textarea>
				{:else if f.kind === 'date'}
					<input class="inp" type="date" aria-label={f.label} value={a(f.id).date ?? ''} oninput={(e) => set(f.id, { date: e.currentTarget.value })} />
				{:else if f.kind === 'yes_no'}
					<div class="ff-yn" role="radiogroup" aria-label={f.label}>
						<label class:on={a(f.id).yes === true}><input type="radio" name="yn-{i}-{f.id}" checked={a(f.id).yes === true} onchange={() => set(f.id, { yes: true })} />Sim</label>
						<label class:on={a(f.id).yes === false}><input type="radio" name="yn-{i}-{f.id}" checked={a(f.id).yes === false} onchange={() => set(f.id, { yes: false })} />Não</label>
					</div>
					{#if f.detail_on_yes && a(f.id).yes === true}
						<input class="inp" aria-label="Detalhe: {f.label}" placeholder="Conte qual" maxlength="2000" value={a(f.id).detail ?? ''} oninput={(e) => set(f.id, { detail: e.currentTarget.value })} />
					{/if}
				{:else if f.kind === 'choice'}
					<div class="ff-ch">
						{#each f.options as o, oi (oi)}
							<label class:on={(a(f.id).choices ?? []).includes(o)}>
								<input type={f.multiple ? 'checkbox' : 'radio'} name="ch-{i}-{f.id}" checked={(a(f.id).choices ?? []).includes(o)} onchange={() => toggle(f, o)} />{o}
							</label>
						{/each}
					</div>
					{#if f.multiple}<p class="help">Pode marcar mais de uma.</p>{/if}
				{/if}
			</fieldset>
		{/if}
	{/each}
</div>

<style>
	.ff { display: grid; gap: 14px; }
	.ff-sec h2 { font-size: 17px; margin: 10px 0 2px; }
	.ff-sec p { margin: 0; color: var(--text2); font-size: 14px; }
	.ff-q { border: 1px solid var(--sep); border-radius: 12px; padding: 12px 14px; margin: 0; display: grid; gap: 8px; min-width: 0; }
	.ff-q.bad { border: 2px solid var(--danger); padding: 11px 13px; }
	.ff-err { margin: 0; font-size: 13px; color: var(--danger); font-weight: 500; }
	legend { font-weight: 600; padding: 0 4px; margin-left: -4px; }
	.req { margin-left: 6px; font-weight: 400; color: var(--text2); font-size: 12px; }
	.help { margin: 0; font-size: 12px; color: var(--text2); }
	.ff-yn, .ff-ch { display: flex; flex-wrap: wrap; gap: 8px; }
	.ff-yn label, .ff-ch label { display: inline-flex; align-items: center; gap: 8px; min-height: 44px; padding: 0 14px; border: 1px solid var(--sep); border-radius: 22px; cursor: pointer; }
	.ff-yn label.on, .ff-ch label.on { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 10%, transparent); }
	.ff-yn input, .ff-ch input { accent-color: var(--accent); }
</style>
