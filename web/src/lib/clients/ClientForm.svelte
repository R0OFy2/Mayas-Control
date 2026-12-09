<script lang="ts">
	// Formulário de cadastro do cliente (CL-01). Usado no inspetor da lista e no painel.
	import Field from '#lib/ui/Field.svelte';
	import { FormState } from '#lib/ui/form.svelte.ts';

	export type ClientDraft = ReturnType<typeof blankClient>;

	let { f = $bindable(), form, id = 'fCli', onsubmit, isNew = false, consents = $bindable({ marketing: false, whatsapp: true, image: false }) }: {
		f: ClientDraft; form: FormState; id?: string; onsubmit: (e: Event) => void; isNew?: boolean;
		consents?: Record<string, boolean>;
	} = $props();

	let more = $state(false);
	let tagText = $state(f.tags.join(', '));
	$effect(() => {
		f.tags = tagText.split(',').map((t) => t.trim()).filter(Boolean);
	});

	async function cep() {
		const d = (f.address.cep ?? '').replace(/\D/g, '');
		if (d.length !== 8) return;
		try {
			// ViaCEP é público e só recebe o CEP.
			const r = await fetch(`https://viacep.com.br/ws/${d}/json/`);
			const j = await r.json();
			if (!j.erro) Object.assign(f.address, { street: j.logradouro, district: j.bairro, city: j.localidade, state: j.uf });
		} catch {
			/* sem rede: a pessoa preenche à mão */
		}
	}
</script>

<script lang="ts" module>
	import type { Client as C } from '#lib/api/types.ts';
	export function blankClient() {
		return {
			full_name: '', nickname: '', phone: '', phone2: '', email: '', birthday: '', gender: 'unspecified',
			document: '', rg: '', instagram: '', facebook: '', profession: '', notes: '', tags: [] as string[],
			default_discount_bp: 0, blocked: false, guardian_id: null as string | null, referred_by_id: null as string | null,
			address: {} as Record<string, string | undefined>
		};
	}
	export function draftFrom(c: C) {
		return {
			full_name: c.full_name, nickname: c.nickname ?? '', phone: c.phone ?? '', phone2: c.phone2 ?? '',
			email: c.email ?? '', birthday: c.birthday ?? '', gender: c.gender ?? 'unspecified', document: c.document ?? '',
			rg: c.rg ?? '', instagram: c.instagram ?? '', facebook: c.facebook ?? '', profession: c.profession ?? '',
			notes: c.notes, tags: [...c.tags], default_discount_bp: c.default_discount_bp, blocked: c.blocked,
			guardian_id: c.guardian_id, referred_by_id: c.referred_by_id, address: { ...c.address } as Record<string, string | undefined>
		};
	}
	/** Corpo para a API: campos vazios viram null. */
	export function toBody(f: ReturnType<typeof blankClient>) {
		const n = (s: string) => (s.trim() ? s.trim() : null);
		return {
			...f, nickname: n(f.nickname), phone: n(f.phone), phone2: n(f.phone2), email: n(f.email),
			birthday: f.birthday || null, document: n(f.document), rg: n(f.rg), instagram: n(f.instagram),
			facebook: n(f.facebook), profession: n(f.profession)
		};
	}
	export type { C };
</script>

<form {id} {onsubmit} style="display:grid;gap:14px" novalidate>
	<Field label="Nome completo" id="c_name" error={form.errors.full_name}>
		<input class="inp" id="c_name" required maxlength="160" autocomplete="off" bind:value={f.full_name} />
	</Field>
	<div class="grid2">
		<Field label="Celular (WhatsApp)" id="c_phone" error={form.errors.phone}>
			<input class="inp" id="c_phone" inputmode="tel" placeholder="(11) 98765-4321" bind:value={f.phone} />
		</Field>
		<Field label="Aniversário" id="c_bday"><input class="inp" id="c_bday" type="date" bind:value={f.birthday} /></Field>
	</div>
	<div class="grid2">
		<Field label="E-mail" id="c_email" error={form.errors.email}><input class="inp" id="c_email" type="email" bind:value={f.email} /></Field>
		<Field label="CPF" id="c_doc" error={form.errors.document} help="Necessário para nota fiscal.">
			<input class="inp" id="c_doc" inputmode="numeric" bind:value={f.document} />
		</Field>
	</div>
	<Field label="Etiquetas" id="c_tags" help="Separe por vírgula. Ex.: VIP, Noiva, Loiro">
		<input class="inp" id="c_tags" bind:value={tagText} />
	</Field>
	{#if isNew}
		<div class="list">
			<label class="li sw-row"><span class="grow">Aceita lembretes e recibos por WhatsApp</span><input type="checkbox" class="sw" bind:checked={consents.whatsapp} /></label>
			<label class="li sw-row"><span class="grow">Aceita receber promoções<small>Consentimento LGPD para campanhas</small></span><input type="checkbox" class="sw" bind:checked={consents.marketing} /></label>
		</div>
	{/if}
	<button type="button" class="lnk" style="justify-self:start" onclick={() => (more = !more)} aria-expanded={more}>
		{more ? 'Menos campos' : 'Mais campos: endereço, redes, documento'}
	</button>
	{#if more}
		<div class="grid2">
			<Field label="Apelido" id="c_nick"><input class="inp" id="c_nick" bind:value={f.nickname} /></Field>
			<Field label="Gênero" id="c_gender">
				<select class="inp" id="c_gender" bind:value={f.gender}>
					<option value="unspecified">Não informar</option><option value="female">Feminino</option>
					<option value="male">Masculino</option><option value="other">Outro</option>
				</select>
			</Field>
		</div>
		<div class="grid2">
			<Field label="Outro telefone" id="c_phone2" error={form.errors.phone2}><input class="inp" id="c_phone2" inputmode="tel" bind:value={f.phone2} /></Field>
			<Field label="RG" id="c_rg"><input class="inp" id="c_rg" bind:value={f.rg} /></Field>
		</div>
		<div class="grid2">
			<Field label="Instagram" id="c_ig"><input class="inp" id="c_ig" placeholder="@usuario" bind:value={f.instagram} /></Field>
			<Field label="Profissão" id="c_prof"><input class="inp" id="c_prof" bind:value={f.profession} /></Field>
		</div>
		<div class="grid2">
			<Field label="CEP" id="c_cep"><input class="inp" id="c_cep" inputmode="numeric" bind:value={f.address.cep} onblur={cep} /></Field>
			<Field label="Número" id="c_num"><input class="inp" id="c_num" bind:value={f.address.number} /></Field>
		</div>
		<Field label="Rua" id="c_street"><input class="inp" id="c_street" bind:value={f.address.street} /></Field>
		<div class="grid2">
			<Field label="Bairro" id="c_district"><input class="inp" id="c_district" bind:value={f.address.district} /></Field>
			<Field label="Cidade / UF" id="c_city"><input class="inp" id="c_city" bind:value={f.address.city} /></Field>
		</div>
		<Field label="Desconto padrão (%)" id="c_disc" error={form.errors.default_discount_bp} help="Aplicado automaticamente na comanda.">
			<input class="inp" id="c_disc" type="number" min="0" max="100" step="0.5"
				value={f.default_discount_bp / 100} oninput={(e) => (f.default_discount_bp = Math.round(Number(e.currentTarget.value) * 100))} />
		</Field>
		<Field label="Observações gerais" id="c_notes"><textarea class="inp" id="c_notes" bind:value={f.notes}></textarea></Field>
		<label class="li sw-row"><span class="grow">Bloquear agendamento online<small>Para quem falta com frequência</small></span><input type="checkbox" class="sw" bind:checked={f.blocked} /></label>
	{/if}
	{#if form.message}<div class="note" role="alert" style="color:var(--danger)">{form.message}</div>{/if}
</form>
