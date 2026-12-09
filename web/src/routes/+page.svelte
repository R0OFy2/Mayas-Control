<script lang="ts">
	import { api, type Health } from '#lib/api/client.ts';

	// Casca provisória: só confirma que a SPA, os tokens e a API estão ligados.
	// As telas reais vêm do protótipo visual.
	const groups = ['Hoje', 'Vender', 'Equipe', 'Dinheiro', 'Clientes', 'Estoque', 'Crescer', 'Ajustes'];

	const swatches = [
		['bg', '--color-bg'],
		['surface', '--color-surface'],
		['surface-2', '--color-surface-2'],
		['text', '--color-text'],
		['text-2', '--color-text-2'],
		['separator', '--color-separator'],
		['accent', '--color-accent']
	] as const;

	const statuses = [
		['Confirmado', '--status-confirmed'],
		['Não confirmado', '--status-unconfirmed'],
		['Aguardando', '--status-waiting'],
		['Em atendimento', '--status-in-service'],
		['Faturado', '--status-billed'],
		['Cancelado', '--status-cancelled']
	] as const;

	let health = $state<{ ok: true; version: string } | { ok: false } | null>(null);

	$effect(() => {
		api<Health>('/health')
			.then((h) => (health = { ok: true, version: h.version }))
			.catch(() => (health = { ok: false }));
	});
</script>

<div class="shell">
	<nav class="sidebar glass" aria-label="Navegação principal">
		<div class="brand">
			<span class="logo" aria-hidden="true">M</span>
			<span>Mayas Control</span>
		</div>
		<ul>
			{#each groups as g (g)}
				<li><span aria-disabled="true">{g}</span></li>
			{/each}
		</ul>
	</nav>

	<main>
		<header class="toolbar">
			<h1>Fundação técnica</h1>
			<p class="status" role="status">
				{#if health === null}
					Verificando a API…
				{:else if health.ok}
					<span class="dot ok" aria-hidden="true"></span> API e banco no ar · v{health.version}
				{:else}
					<span class="dot err" aria-hidden="true"></span> API indisponível
				{/if}
			</p>
		</header>

		<section class="card">
			<h2>Cores</h2>
			<ul class="swatches">
				{#each swatches as [name, token] (token)}
					<li>
						<span class="chip" style:background="var({token})"></span>
						<code>{name}</code>
					</li>
				{/each}
			</ul>
		</section>

		<section class="card">
			<h2>Status da agenda</h2>
			<ul class="statuses">
				{#each statuses as [label, token] (token)}
					<li style:--status="var({token})">{label}</li>
				{/each}
			</ul>
		</section>

		<section class="card">
			<h2>Ações</h2>
			<div class="row">
				<button class="primary" type="button">Novo agendamento</button>
				<button type="button">Cancelar</button>
				<span class="num total">R$ 1.234,56</span>
			</div>
		</section>
	</main>
</div>

<style>
	.shell {
		display: grid;
		grid-template-columns: 240px 1fr;
		min-height: 100dvh;
	}

	.sidebar {
		position: sticky;
		top: 0;
		height: 100dvh;
		padding: var(--space-4);
		border-right: 1px solid var(--color-separator);
	}

	.brand {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		font: var(--text-headline);
		margin-bottom: var(--space-5);
	}

	.logo {
		display: grid;
		place-items: center;
		width: 28px;
		height: 28px;
		border-radius: var(--radius-control);
		background: var(--color-accent);
		color: var(--color-on-accent);
		font: var(--text-headline);
	}

	.sidebar ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-1);
	}

	.sidebar li span {
		display: flex;
		align-items: center;
		min-height: var(--touch-target);
		padding: 0 var(--space-3);
		border-radius: var(--radius-control);
		color: var(--color-text-2);
	}

	main {
		padding: var(--space-6);
		display: grid;
		gap: var(--space-5);
		align-content: start;
		max-width: 960px;
	}

	.toolbar h1 {
		font: var(--text-large-title);
	}

	.status {
		margin-top: var(--space-2);
		font: var(--text-secondary);
		color: var(--color-text-2);
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}

	.dot {
		width: 8px;
		height: 8px;
		border-radius: 50%;
	}
	.dot.ok {
		background: var(--status-confirmed);
	}
	.dot.err {
		background: var(--status-cancelled);
	}

	.card {
		background: var(--color-surface);
		border-radius: var(--radius-card);
		padding: var(--space-5);
		box-shadow: var(--color-surface-2-shadow);
	}

	.card h2 {
		font: var(--text-title-2);
		margin-bottom: var(--space-4);
	}

	.swatches,
	.statuses {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-4);
	}

	.swatches li {
		display: grid;
		justify-items: center;
		gap: var(--space-2);
		font: var(--text-caption);
		color: var(--color-text-2);
	}

	.chip {
		width: 56px;
		height: 56px;
		border-radius: var(--radius-card);
		border: 1px solid var(--color-separator);
	}

	.statuses li {
		padding: var(--space-2) var(--space-3);
		border-left: var(--status-bar-width) solid var(--status);
		border-radius: var(--radius-tag);
		background: var(--color-bg);
		font: var(--text-secondary);
	}

	.row {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}

	button {
		min-height: var(--control-height);
		padding: 0 var(--space-4);
		border-radius: var(--radius-control);
		border: 1px solid var(--color-separator);
		background: var(--color-surface);
		color: var(--color-text);
		font: var(--text-headline);
		cursor: pointer;
		transition: transform var(--motion-spring);
	}
	button:active {
		transform: scale(0.97);
	}

	button.primary {
		background: var(--color-accent);
		border-color: transparent;
		color: var(--color-on-accent);
	}

	.total {
		margin-left: auto;
		font: var(--text-title-1);
	}

	@media (max-width: 720px) {
		.shell {
			grid-template-columns: 1fr;
		}
		.sidebar {
			display: none;
		}
		main {
			padding: var(--space-4);
		}
	}
</style>
