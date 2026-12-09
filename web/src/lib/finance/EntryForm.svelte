<script lang="ts" module>
	export type EntryDraft = {
		id?: string; version?: number; kind: 'entry' | 'advance' | 'adjust'; direction: 'in' | 'out'; description: string;
		category_id: string; account_id: string; method_id: string; gross_cents: number; fee_cents: number; due_on: string;
		competence_on: string; paid: boolean; settled_on: string; counterparty: string; notes: string; document: string;
		professional_id: string; repeat: boolean; frequency: 'weekly' | 'monthly' | 'yearly'; count: number; recurrence_id?: string | null;
	};
	export function blankEntry(direction: 'in' | 'out', today: string): EntryDraft {
		return {
			kind: 'entry', direction, description: '', category_id: '', account_id: '', method_id: '', gross_cents: 0, fee_cents: 0,
			due_on: today, competence_on: today, paid: false, settled_on: today, counterparty: '', notes: '', document: '',
			professional_id: '', repeat: false, frequency: 'monthly', count: 12
		};
	}
</script>

<script lang="ts">
	// Lançamento manual (FN-01, FN-03): receita, despesa, vale ou
	// organizacional, com recorrência e baixa na hora.
	import { post, put } from '#lib/api/client.ts';
	import type { Account, Entry, FinCategory, PaymentMethod, Professional } from '#lib/api/types.ts';
	import { FormState } from '#lib/ui/form.svelte.ts';
	import Field from '#lib/ui/Field.svelte';
	import Money from '#lib/ui/Money.svelte';
	import Seg from '#lib/ui/Seg.svelte';
	import { brl } from '#lib/format.ts';

	let {
		draft = $bindable(),
		accounts,
		categories,
		methods,
		pros,
		onsaved
	}: {
		draft: EntryDraft; accounts: Account[]; categories: FinCategory[]; methods: PaymentMethod[]; pros: Professional[];
		onsaved: (e: Entry[]) => void;
	} = $props();

	const form = new FormState();
	let scope = $state<'this' | 'following'>('this');
	const editing = $derived(!!draft.id);
	const dir = $derived(draft.kind === 'advance' ? 'out' : draft.direction);
	const cats = $derived(categories.filter((c) => c.active && c.direction === dir));

	export async function submit() {
		const d = draft;
		if (editing) {
			const r = await form.run(
				() =>
					put<Entry[]>(`/finance/entries/${d.id}`, {
						description: d.description, category_id: d.category_id || null, account_id: d.account_id || null, gross_cents: d.gross_cents,
						fee_cents: d.fee_cents, due_on: d.due_on, competence_on: d.competence_on, counterparty: d.counterparty, notes: d.notes,
						document: d.document, professional_id: d.professional_id || null, version: d.version, scope
					}),
				'Lançamento salvo'
			);
			if (r) onsaved(r);
			return;
		}
		const r = await form.run(
			() =>
				post<Entry[]>('/finance/entries', {
					kind: d.kind, direction: dir, description: d.description, category_id: d.category_id || null, account_id: d.account_id || null,
					method_id: d.method_id || null, gross_cents: d.gross_cents, fee_cents: d.fee_cents, due_on: d.due_on,
					competence_on: d.competence_on || null, settled_on: d.paid || d.kind === 'adjust' ? d.settled_on : null,
					counterparty: d.counterparty, notes: d.notes, document: d.document, professional_id: d.professional_id || null,
					recurrence: d.repeat ? { frequency: d.frequency, interval: 1, count: d.count } : null
				}),
			d.repeat ? `${d.count} lançamentos criados` : 'Lançamento criado'
		);
		if (r) onsaved(r);
	}
</script>

<form
	class="stack"
	onsubmit={(e) => {
		e.preventDefault();
		submit();
	}}
>
	{#if !editing}
		<Seg
			label="Tipo"
			bind:value={() => (draft.kind === 'entry' ? draft.direction : draft.kind), (v) => {
				if (v === 'in' || v === 'out') {
					draft.kind = 'entry';
					draft.direction = v;
				} else draft.kind = v as 'advance' | 'adjust';
				draft.category_id = '';
			}}
			options={[['out', 'Despesa'], ['in', 'Receita'], ['advance', 'Vale'], ['adjust', 'Organizacional']]}
		/>
		{#if draft.kind === 'advance'}<p class="help">Adiantamento à profissional. Fica registrado para descontar no fechamento de comissões.</p>{/if}
		{#if draft.kind === 'adjust'}<p class="help">Entra no resultado, mas não mexe no saldo de nenhuma conta (ex.: depreciação, permuta).</p>{/if}
	{/if}
	<Field label="Descrição" id="en-d" error={form.errors.description}>
		<input id="en-d" class="inp" bind:value={draft.description} placeholder={dir === 'out' ? 'Ex.: Aluguel de dezembro' : 'Ex.: Aluguel de cadeira'} />
	</Field>
	{#if draft.kind === 'advance'}
		<Field label="Profissional" id="en-p" error={form.errors.professional_id}>
			<select id="en-p" class="inp" bind:value={draft.professional_id}>
				<option value="">Escolha</option>
				{#each pros.filter((p) => p.active) as p (p.id)}<option value={p.id}>{p.display_name}</option>{/each}
			</select>
		</Field>
	{:else}
		<Field label={dir === 'out' ? 'Fornecedor ou favorecido' : 'Pagador'} id="en-cp">
			<input id="en-cp" class="inp" bind:value={draft.counterparty} />
		</Field>
	{/if}
	<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
		<Field label="Valor (R$)" id="en-v" error={form.errors.gross_cents}><Money id="en-v" bind:value={draft.gross_cents} /></Field>
		<Field label="Taxa (R$)" id="en-f" help={draft.fee_cents ? `Líquido ${brl(draft.gross_cents - draft.fee_cents)}` : ''}>
			<Money id="en-f" bind:value={draft.fee_cents} />
		</Field>
	</div>
	<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
		<Field label="Vencimento" id="en-due" error={form.errors.due_on}><input id="en-due" type="date" class="inp" bind:value={draft.due_on} /></Field>
		<Field label="Competência" id="en-comp" help="Mês do resultado"><input id="en-comp" type="date" class="inp" bind:value={draft.competence_on} /></Field>
	</div>
	<Field label="Categoria" id="en-c" error={form.errors.category_id}>
		<select id="en-c" class="inp" bind:value={draft.category_id}>
			<option value="">{draft.kind === 'advance' ? 'Vales e adiantamentos' : 'Sem categoria'}</option>
			{#each cats as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
		</select>
	</Field>
	{#if draft.kind !== 'adjust'}
		<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
			<Field label="Conta" id="en-a" error={form.errors.account_id}>
				<select id="en-a" class="inp" bind:value={draft.account_id}>
					<option value="">Definir na baixa</option>
					{#each accounts.filter((a) => a.active) as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
				</select>
			</Field>
			{#if !editing}
				<Field label="Forma" id="en-m">
					<select id="en-m" class="inp" bind:value={draft.method_id}>
						<option value="">Não informar</option>
						{#each methods as m (m.id)}<option value={m.id}>{m.name}</option>{/each}
					</select>
				</Field>
			{/if}
		</div>
	{/if}
	{#if !editing && draft.kind !== 'adjust'}
		<label class="sw-row"><span>Já {dir === 'out' ? 'paguei' : 'recebi'}</span><input type="checkbox" class="sw" bind:checked={draft.paid} /></label>
		{#if draft.paid}
			<Field label="Data do pagamento" id="en-s" error={form.errors.settled_on}><input id="en-s" type="date" class="inp" bind:value={draft.settled_on} /></Field>
		{/if}
		<label class="sw-row"><span>Repetir</span><input type="checkbox" class="sw" bind:checked={draft.repeat} /></label>
		{#if draft.repeat}
			<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
				<Field label="Frequência" id="en-fr">
					<select id="en-fr" class="inp" bind:value={draft.frequency}>
						<option value="weekly">Semanal</option><option value="monthly">Mensal</option><option value="yearly">Anual</option>
					</select>
				</Field>
				<Field label="Vezes" id="en-n" error={form.errors.recurrence}><input id="en-n" type="number" min="2" max="60" class="inp" bind:value={draft.count} /></Field>
			</div>
		{/if}
	{/if}
	<div style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
		<Field label="Documento" id="en-doc" help="Nota, boleto, recibo"><input id="en-doc" class="inp" bind:value={draft.document} /></Field>
		<Field label="Observação" id="en-o"><input id="en-o" class="inp" bind:value={draft.notes} /></Field>
	</div>
	{#if editing && draft.recurrence_id}
		<Seg label="Aplicar em" bind:value={scope} options={[['this', 'Só neste'], ['following', 'Neste e nos próximos']]} />
	{/if}
	{#if form.message}<div class="banner err" role="alert">{form.message}</div>{/if}
	<div><button class="btn pri" disabled={form.busy}>{editing ? 'Salvar' : 'Lançar'}</button></div>
</form>
