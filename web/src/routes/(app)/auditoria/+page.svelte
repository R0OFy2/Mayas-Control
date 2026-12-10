<script lang="ts">
	import { get, qs } from '#lib/api/client.ts';
	import type { AuditEntry } from '#lib/api/types.ts';
	import { dateTimeBR, downloadCsv } from '#lib/format.ts';
	import { session } from '#lib/stores/session.svelte.ts';
	import Page from '#lib/ui/Page.svelte';
	import Icon from '#lib/ui/Icon.svelte';
	import Inspector from '#lib/ui/Inspector.svelte';
	import Empty from '#lib/ui/Empty.svelte';

	let q = $state('');
	let entity = $state('');
	let from = $state('');
	let to = $state('');
	let rows = $state<AuditEntry[]>([]);
	// quem fez: pessoa do salão, suporte Mayas (com autorização) ou integração por chave
	const who = (r: AuditEntry) => (r.staff_name ? `${r.staff_name} (suporte Mayas)` : r.api_key_name ? `Integração: ${r.api_key_name}` : (r.actor_name ?? 'Sistema'));
	let more = $state(true);
	let sel = $state<AuditEntry | null>(null);
	let open = $state(false);

	const ENT: [string, string][] = [['', 'Tudo'], ['tenant', 'Empresa'], ['user', 'Acessos'], ['access_profile', 'Perfis'], ['professional', 'Profissionais'], ['client', 'Clientes'], ['appointment', 'Agenda'], ['order', 'Comandas'], ['transaction', 'Financeiro'], ['cash_session', 'Caixa'], ['commission_payout', 'Comissões'], ['service', 'Serviços'], ['product', 'Produtos']];

	async function load(append = false) {
		const p = qs({
			q, entity_type: entity, limit: 100,
			from: from ? new Date(from + 'T00:00:00').toISOString() : '',
			to: to ? new Date(to + 'T23:59:59').toISOString() : '',
			before_id: append ? rows.at(-1)?.id : ''
		});
		const r = await get<AuditEntry[]>(`/audit${p}`);
		rows = append ? [...rows, ...r] : r;
		more = r.length === 100;
	}
	let t: ReturnType<typeof setTimeout>;
	$effect(() => {
		void [q, entity, from, to];
		clearTimeout(t);
		t = setTimeout(() => load(), 250);
	});

	function diff(e: AuditEntry): [string, string, string][] {
		const b = (e.before ?? {}) as Record<string, unknown>;
		const a = (e.after ?? {}) as Record<string, unknown>;
		if (typeof b !== 'object' || typeof a !== 'object') return [];
		const keys = new Set([...Object.keys(b), ...Object.keys(a)]);
		return [...keys].filter((k) => JSON.stringify(b[k]) !== JSON.stringify(a[k]) && !['version', 'updated_at'].includes(k))
			.map((k) => [k, fmt(b[k]), fmt(a[k])]);
	}
	const fmt = (v: unknown) => (v === undefined || v === null ? '—' : typeof v === 'object' ? JSON.stringify(v) : String(v));

	function exportCsv() {
		downloadCsv('auditoria.csv', [['Quando', 'Quem', 'Ação', 'Entidade', 'Id'], ...rows.map((r) => [dateTimeBR(r.occurred_at), who(r), r.action, r.entity_type, r.entity_id ?? ''])]);
	}
</script>

<Page title="Auditoria" subtitle="Quem fez o quê, quando, com valores antes e depois">
	{#snippet actions()}<span class="sp"></span>{#if session.can('audit', 'special') || session.me?.is_owner}<button class="btn" onclick={exportCsv}><Icon name="down" />Exportar CSV</button>{/if}{/snippet}
	<div class="toolbar-list">
		<input class="inp" type="search" placeholder="Buscar em ações e valores" aria-label="Buscar no log" bind:value={q} />
		<select class="inp" style="max-width:180px" aria-label="Tipo de registro" bind:value={entity}>{#each ENT as [v, l] (v)}<option value={v}>{l}</option>{/each}</select>
		<input class="inp" style="max-width:160px" type="date" aria-label="De" bind:value={from} />
		<input class="inp" style="max-width:160px" type="date" aria-label="Até" bind:value={to} />
	</div>
	{#if !rows.length}
		<Empty text="Nada encontrado com esses filtros." />
	{:else}
		<table class="tbl">
			<thead><tr><th>Quando</th><th>Quem</th><th>Ação</th><th>Registro</th></tr></thead>
			<tbody>
				{#each rows as r (r.id)}
					<tr onclick={() => { sel = r; open = true; }}>
						<td class="sec" style="white-space:nowrap">{dateTimeBR(r.occurred_at)}</td>
						<td>{who(r)}</td>
						<td><code>{r.action}</code></td>
						<td class="sec">{r.entity_type}</td>
					</tr>
				{/each}
			</tbody>
		</table>
		{#if more}<div style="margin-top:12px"><button class="btn" onclick={() => load(true)}>Carregar mais</button></div>{/if}
	{/if}
</Page>

<Inspector bind:open title={sel?.action ?? ''} subtitle={sel ? `${who(sel)} · ${dateTimeBR(sel.occurred_at)}` : ''}>
	{#if sel}
		{@const d = diff(sel)}
		{#if d.length}
			<table class="matrix"><thead><tr><th>Campo</th><th>Antes</th><th>Depois</th></tr></thead>
				<tbody>{#each d as [k, b, a] (k)}<tr><td><code>{k}</code></td><td style="text-align:left;word-break:break-all">{b}</td><td style="text-align:left;word-break:break-all">{a}</td></tr>{/each}</tbody></table>
		{:else}
			<pre class="note" style="white-space:pre-wrap;font-size:12px">{JSON.stringify(sel.after ?? sel.before, null, 2)}</pre>
		{/if}
	{/if}
</Inspector>
