<script lang="ts">
	import { goto } from '$app/navigation';
	import { post } from '#lib/api/client.ts';
	import Field from '#lib/ui/Field.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	let email = $state('');
	let password = $state('');
	const form = new FormState();
	async function submit(e: Event) {
		e.preventDefault();
		const r = await form.run(() => post('/staff/login', { email, password }));
		if (r) goto('/backoffice');
	}
</script>

<svelte:head><title>Backoffice · Mayas Control</title></svelte:head>

<div class="auth">
	<form class="auth-card card" onsubmit={submit}>
		<div class="brand"><span class="mark">M</span><div><b>Backoffice</b><span>Equipe Mayas</span></div></div>
		<h1 style="font-size:24px;margin:8px 0 4px">Entrar</h1>
		<p class="sec" style="margin:0 0 12px">Área interna. Salões entram em /entrar.</p>
		<Field label="E-mail" id="st_email" error={form.errors.email}><input class="inp" id="st_email" type="email" autocomplete="username" required bind:value={email} /></Field>
		<Field label="Senha" id="st_pw" error={form.errors.password}><input class="inp" id="st_pw" type="password" autocomplete="current-password" required bind:value={password} /></Field>
		<button class="btn pri" style="width:100%;margin-top:6px" disabled={form.busy}>Entrar</button>
	</form>
</div>

<style>
	.mark { width: 34px; height: 34px; border-radius: 9px; background: var(--accent); color: var(--on-accent); display: grid; place-items: center; font-weight: 700; }
	.brand div { display: grid; }
	.brand span { font-size: 12px; color: var(--text2); }
	form { display: grid; gap: 12px; }
</style>
