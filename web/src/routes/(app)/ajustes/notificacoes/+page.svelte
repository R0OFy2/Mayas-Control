<script lang="ts">
	import { get, put } from '#lib/api/client.ts';
	import Page from '#lib/ui/Page.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	type Pref = { event: string; label: string; channels: string[] };
	let prefs = $state<Pref[]>([]);
	const form = new FormState();
	const CH: [string, string][] = [['web', 'No sistema'], ['app', 'App'], ['email', 'E-mail']];
	$effect(() => { get<Pref[]>('/me/notification-prefs').then((r) => (prefs = r)); });

	function toggle(p: Pref, c: string) {
		p.channels = p.channels.includes(c) ? p.channels.filter((x) => x !== c) : [...p.channels, c];
	}
	async function save() {
		const r = await form.run(() => put<Pref[]>('/me/notification-prefs', prefs.map(({ event, channels }) => ({ event, channels }))), 'Preferências salvas');
		if (r) prefs = r;
	}
</script>

<Page title="Notificações" subtitle="Escolha por qual canal quer saber de cada evento">
	<div class="settings-list">
		<table class="tbl">
			<thead><tr><th>Evento</th>{#each CH as [, l] (l)}<th class="num">{l}</th>{/each}</tr></thead>
			<tbody>
				{#each prefs as p (p.event)}
					<tr style="cursor:default">
						<td>{p.label}</td>
						{#each CH as [c, l] (c)}<td class="num"><input type="checkbox" class="sw" checked={p.channels.includes(c)} onchange={() => toggle(p, c)} aria-label="{p.label} por {l}" /></td>{/each}
					</tr>
				{/each}
			</tbody>
		</table>
		<div><button class="btn pri" onclick={save} disabled={form.busy}>Salvar</button></div>
		<p class="help-box">Novidades do produto aparecem só no sino e podem ser desligadas. Nada de pop-up de venda.</p>
	</div>
</Page>
