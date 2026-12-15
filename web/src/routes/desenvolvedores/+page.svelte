<script lang="ts">
	// Documentação pública da API e dos webhooks (PL-02), gerada do contrato
	// OpenAPI que o próprio servidor publica.
	import { get } from '#lib/api/client.ts';

	type Schema = { type?: string | string[]; format?: string; description?: string; $ref?: string; items?: Schema; properties?: Record<string, Schema>; required?: string[]; enum?: string[]; oneOf?: Schema[]; allOf?: Schema[] };
	type Param = { name: string; in: string; description?: string; required?: boolean; schema?: Schema };
	type Op = { tags?: string[]; summary?: string; description?: string; operationId?: string; parameters?: Param[]; requestBody?: { content?: Record<string, { schema?: Schema }> }; responses?: Record<string, { description?: string; content?: Record<string, { schema?: Schema }> }> };
	type Spec = { info: { title: string; version: string }; paths: Record<string, Record<string, Op>>; components?: { schemas?: Record<string, Schema> } };
	type Ev = { event: string; label: string };

	let spec = $state<Spec | null>(null);
	let events = $state<Ev[]>([]);
	let failed = $state(false);
	let q = $state('');
	let open = $state<string | null>(null);

	async function load() {
		try {
			[spec, events] = await Promise.all([get<Spec>('/openapi.json'), get<Ev[]>('/public/webhook-events')]);
		} catch {
			failed = true;
		}
	}
	$effect(() => { load(); });

	// Rotas internas do app (login, assinatura, integrações) não servem a integrações.
	const HIDDEN = ['auth', 'me', 'subscription', 'integrations', 'health'];
	const TAGS: Record<string, string> = {
		agenda: 'Agenda', clients: 'Clientes', catalog: 'Serviços e produtos', orders: 'Comandas', cash: 'Caixa',
		finance: 'Financeiro', commissions: 'Comissões', stock: 'Estoque', packages: 'Pacotes', marketing: 'Marketing',
		reports: 'Relatórios', team: 'Equipe', settings: 'Configurações', audit: 'Auditoria', public: 'Páginas públicas'
	};
	const METHODS = ['get', 'post', 'put', 'patch', 'delete'];

	type Row = { id: string; method: string; path: string; op: Op; tag: string };
	const rows = $derived.by(() => {
		const out: Row[] = [];
		for (const [path, ops] of Object.entries(spec?.paths ?? {})) {
			for (const m of METHODS) {
				const op = ops[m];
				if (!op) continue;
				const tag = op.tags?.[0] ?? 'outros';
				if (HIDDEN.includes(tag) || path.includes('/webhook')) continue;
				out.push({ id: `${m}-${path}`, method: m.toUpperCase(), path, op, tag });
			}
		}
		return out;
	});
	const filtered = $derived.by(() => {
		const t = q.trim().toLowerCase();
		return t ? rows.filter((r) => `${r.path} ${r.op.summary ?? ''} ${TAGS[r.tag] ?? r.tag}`.toLowerCase().includes(t)) : rows;
	});
	const byTag = $derived.by(() => {
		const g = new Map<string, Row[]>();
		for (const r of filtered) g.set(r.tag, [...(g.get(r.tag) ?? []), r]);
		return [...g.entries()].sort((a, b) => (TAGS[a[0]] ?? a[0]).localeCompare(TAGS[b[0]] ?? b[0], 'pt-BR'));
	});

	const refName = (s?: Schema) => s?.$ref?.split('/').pop();
	function resolve(s?: Schema): Schema | undefined {
		const n = refName(s);
		return n ? spec?.components?.schemas?.[n] : s;
	}
	function typeOf(s?: Schema): string {
		if (!s) return '';
		const n = refName(s);
		if (n) return n;
		if (s.items) return `${typeOf(s.items)}[]`;
		if (s.oneOf) return s.oneOf.map(typeOf).filter((x) => x !== 'null').join(' | ');
		if (s.allOf) return s.allOf.map(typeOf).join(' & ');
		const t = Array.isArray(s.type) ? s.type.filter((x) => x !== 'null').join(' | ') : (s.type ?? 'objeto');
		return s.format ? `${t} (${s.format})` : t;
	}
	// Junta propriedades de `allOf` (structs com campos achatados).
	function flat(s: Schema | undefined, depth = 0): { props: Record<string, Schema>; req: string[] } {
		const r = resolve(s);
		if (!r || depth > 5) return { props: {}, req: [] };
		const out = { props: { ...(r.properties ?? {}) }, req: [...(r.required ?? [])] };
		for (const part of r.allOf ?? []) {
			const f = flat(part, depth + 1);
			Object.assign(out.props, f.props);
			out.req.push(...f.req);
		}
		return out;
	}
	const fields = (s?: Schema) => {
		const { props, req } = flat(s?.items ?? s);
		return Object.entries(props)
			.sort(([a], [b]) => Number(req.includes(b)) - Number(req.includes(a)) || a.localeCompare(b))
			.map(([k, v]) => ({ name: k, type: typeOf(v), desc: v.description ?? '', required: req.includes(k) }));
	};
	const pathParams = (p: string) => [...p.matchAll(/\{(\w+)\}/g)].map((m) => m[1] ?? '');
	const okResponse = (op: Op) => Object.entries(op.responses ?? {}).find(([c]) => c.startsWith('2'));
	const body = (op: Op) => op.requestBody?.content?.['application/json']?.schema;
	const base = typeof location !== 'undefined' ? location.origin : 'https://app.mayascontrol.com.br';

	const NODE = `import crypto from 'node:crypto';

// req.rawBody = corpo exatamente como chegou (texto).
function confere(rawBody, header, segredo) {
  const partes = Object.fromEntries(header.split(',').map((p) => p.split('=')));
  const esperado = crypto.createHmac('sha256', segredo)
    .update(\`\${partes.t}.\${rawBody}\`).digest('hex');
  const recente = Math.abs(Date.now() / 1000 - Number(partes.t)) < 300;
  return recente && crypto.timingSafeEqual(Buffer.from(esperado), Buffer.from(partes.v1));
}`;
	const PY = `import hmac, hashlib, time

def confere(raw_body: bytes, header: str, segredo: str) -> bool:
    partes = dict(p.split("=", 1) for p in header.split(","))
    msg = partes["t"].encode() + b"." + raw_body
    esperado = hmac.new(segredo.encode(), msg, hashlib.sha256).hexdigest()
    recente = abs(time.time() - int(partes["t"])) < 300
    return recente and hmac.compare_digest(esperado, partes["v1"])`;
	const SAMPLE = `{
  "id": "0193f5c2-7d1e-7b3a-9c4e-2f8a1b6d0e55",
  "type": "appointment.created",
  "created_at": "2026-12-10T14:03:22.418Z",
  "entity": { "type": "appointment", "id": "0193f5c2-7c90-..." },
  "data": { "...": "estado do registro depois do evento" }
}`;
</script>

<svelte:head><title>API do Mayas Control</title></svelte:head>

<div class="docs">
	<aside class="dnav" aria-label="Seções">
		<a class="dbrand" href="#inicio"><span class="mark">M</span><b>API do Mayas Control</b></a>
		<nav>
			<a href="#inicio">Começando</a>
			<a href="#autenticacao">Autenticação</a>
			<a href="#erros">Erros e limites</a>
			<a href="#webhooks">Webhooks</a>
			<a href="#eventos">Eventos</a>
			<div class="lh">Recursos</div>
			{#each byTag as [tag] (tag)}<a href="#t-{tag}">{TAGS[tag] ?? tag}</a>{/each}
		</nav>
	</aside>
	<main>
		<section id="inicio">
			<h1>API do Mayas Control</h1>
			<p class="lead">A mesma API que o sistema usa por dentro, aberta para você ligar o salão a um site, chatbot, planilha ou ERP. Inclusa em todos os planos.</p>
			<div class="kv2"><div><span>Endereço</span><code>{base}/api</code></div><div><span>Formato</span><code>JSON, UTF-8</code></div><div><span>Contrato</span><a href="/api/openapi.json">openapi.json</a></div></div>
			<p>Valores em dinheiro vêm em centavos (<code>price_cents: 9000</code> = R$ 90,00), quantidades de estoque em milésimos, datas em ISO 8601 e ids em UUID.</p>
		</section>

		<section id="autenticacao">
			<h2>Autenticação</h2>
			<p>O proprietário cria a chave em <b>Configurações › Integrações e exportação de dados</b> e escolhe o que ela pode fazer: somente leitura, agenda e clientes, ou completo. A chave age em nome de quem a criou, nunca pode mais do que essa pessoa e aparece com o nome dela na auditoria.</p>
			<pre><code>curl {base}/api/clients?q=ana \
  -H "Authorization: Bearer mk_sua_chave"</code></pre>
			<p>Chaves não alcançam login, senha, assinatura nem a própria tela de integrações. Revogar uma chave corta o acesso na hora.</p>
		</section>

		<section id="erros">
			<h2>Erros e limites</h2>
			<table class="tbl"><thead><tr><th>Código</th><th>Quando</th></tr></thead><tbody>
				<tr><td>400</td><td>Dado inválido. O corpo traz <code>field</code> com o campo e <code>message</code> em português.</td></tr>
				<tr><td>401</td><td>Chave ausente, errada ou revogada.</td></tr>
				<tr><td>402</td><td>Assinatura do salão em atraso ou em modo leitura: só leitura liberada.</td></tr>
				<tr><td>403</td><td>A chave não tem permissão para a ação.</td></tr>
				<tr><td>404</td><td>Registro não existe neste salão.</td></tr>
				<tr><td>409</td><td>Regra de negócio, como horário ocupado ou versão desatualizada.</td></tr>
				<tr><td>429</td><td>Mais de 600 requisições por minuto na mesma chave. Espere um pouco e tente de novo.</td></tr>
			</tbody></table>
			<pre><code>{`{ "error": "invalid", "message": "Informe o nome.", "field": "full_name" }`}</code></pre>
		</section>

		<section id="webhooks">
			<h2>Webhooks</h2>
			<p>Cadastre um endereço <code>https://</code> e escolha os eventos. Cada evento chega como <code>POST</code> com o JSON abaixo e estes cabeçalhos:</p>
			<table class="tbl"><tbody>
				<tr><td><code>Mayas-Signature</code></td><td><code>t=&lt;unix&gt;,v1=&lt;hex&gt;</code>: HMAC-SHA256 de <code>"&lt;t&gt;.&lt;corpo&gt;"</code> com o segredo do webhook.</td></tr>
				<tr><td><code>Mayas-Event</code></td><td>Tipo do evento, como <code>order.billed</code>.</td></tr>
				<tr><td><code>Mayas-Delivery</code></td><td>Id da entrega. Use para ignorar repetidas.</td></tr>
			</tbody></table>
			<pre><code>{SAMPLE}</code></pre>
			<p>Responda com qualquer código 2xx em até 10 segundos. Sem isso, tentamos de novo depois de 1 min, 5 min, 30 min, 2 h, 6 h e 24 h. Depois de 10 eventos seguidos sem entrega o webhook é desligado e o proprietário é avisado. O histórico de cada entrega, com o código de resposta, fica na tela de integrações.</p>
			<h3>Conferindo a assinatura</h3>
			<div class="grid2c"><div><div class="cap">Node.js</div><pre><code>{NODE}</code></pre></div><div><div class="cap">Python</div><pre><code>{PY}</code></pre></div></div>
		</section>

		<section id="eventos">
			<h2>Eventos</h2>
			{#if events.length}
				<table class="tbl"><thead><tr><th>Evento</th><th>Quando acontece</th></tr></thead><tbody>
					{#each events as e (e.event)}<tr><td><code>{e.event}</code></td><td>{e.label}</td></tr>{/each}
				</tbody></table>
			{/if}
		</section>

		<section>
			<div class="res-h">
				<h2>Recursos</h2>
				<input class="inp" type="search" placeholder="Buscar rota ou recurso" aria-label="Buscar rota" bind:value={q} />
			</div>
			{#if failed}
				<p class="empty card">Não foi possível carregar o contrato da API. <button class="lnk" onclick={load}>Tentar de novo</button></p>
			{:else if !spec}
				<div class="card skeleton" style="height:200px"></div>
			{:else if filtered.length === 0}
				<p class="empty card">Nenhuma rota encontrada para “{q}”.</p>
			{/if}
			{#each byTag as [tag, list] (tag)}
				<div class="tag-g" id="t-{tag}">
					<h3>{TAGS[tag] ?? tag}</h3>
					<div class="card">
						{#each list as r (r.id)}
							<div class="op">
								<button class="op-h" onclick={() => (open = open === r.id ? null : r.id)} aria-expanded={open === r.id}>
									<span class="m m-{r.method.toLowerCase()}">{r.method}</span>
									<code class="p">{r.path}</code>
									<span class="s">{r.op.summary ?? ''}</span>
								</button>
								{#if open === r.id}
									{@const ok = okResponse(r.op)}
									{@const b = body(r.op)}
									<div class="op-b">
										{#if r.op.description}<p>{r.op.description}</p>{/if}
										{#if pathParams(r.path).length || r.op.parameters?.length}
											<div class="cap">Parâmetros</div>
											<table class="tbl mini"><tbody>
												{#each pathParams(r.path) as p (p)}<tr><td><code>{p}</code></td><td>no caminho</td><td>obrigatório</td><td></td></tr>{/each}
												{#each r.op.parameters ?? [] as p (p.name)}<tr><td><code>{p.name}</code></td><td>{typeOf(p.schema)}</td><td>{p.required ? 'obrigatório' : 'opcional'}</td><td>{p.description ?? ''}</td></tr>{/each}
											</tbody></table>
										{/if}
										{#if b}
											<div class="cap">Corpo ({typeOf(b)})</div>
											{@const fs = fields(b)}
											{#if fs.length}
												<table class="tbl mini"><tbody>
													{#each fs as f (f.name)}<tr><td><code>{f.name}</code></td><td>{f.type}</td><td>{f.required ? 'obrigatório' : 'opcional'}</td><td>{f.desc}</td></tr>{/each}
												</tbody></table>
											{/if}
										{/if}
										{#if ok}
											<div class="cap">Resposta {ok[0]}{ok[1].content?.['application/json']?.schema ? ` (${typeOf(ok[1].content['application/json'].schema)})` : ''}</div>
											{@const rf = fields(ok[1].content?.['application/json']?.schema)}
											{#if rf.length}
												<table class="tbl mini"><tbody>
													{#each rf as f (f.name)}<tr><td><code>{f.name}</code></td><td>{f.type}</td><td>{f.desc}</td></tr>{/each}
												</tbody></table>
											{/if}
										{/if}
									</div>
								{/if}
							</div>
						{/each}
					</div>
				</div>
			{/each}
		</section>
	</main>
</div>

<style>
	.docs { display: grid; grid-template-columns: 260px minmax(0, 1fr); min-height: 100vh; background: var(--bg); }
	.dnav { position: sticky; top: 0; height: 100vh; overflow: auto; padding: 20px 16px; border-right: 1px solid var(--sep); background: var(--surface); }
	.dbrand { display: flex; align-items: center; gap: 10px; color: var(--text); text-decoration: none; margin-bottom: 18px; }
	.mark { width: 30px; height: 30px; border-radius: 8px; background: var(--accent); color: var(--on-accent); display: grid; place-items: center; font-weight: 700; }
	nav { display: grid; gap: 2px; }
	.dnav nav a { color: var(--text); text-decoration: none; padding: 6px 8px; border-radius: 8px; font-size: 14px; }
	.dnav nav a:hover { background: var(--fill); }
	.dnav nav .lh { margin-top: 14px; }
	main { padding: 32px 40px 80px; max-width: 980px; display: grid; gap: 40px; }
	h1 { font-size: 34px; letter-spacing: -0.02em; margin: 0 0 8px; }
	h2 { font-size: 22px; margin: 0 0 12px; }
	h3 { font-size: 16px; margin: 18px 0 8px; }
	p { line-height: 1.55; margin: 0 0 12px; }
	.lead { font-size: 17px; color: var(--text2); }
	.kv2 { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px; margin: 16px 0; }
	.kv2 div { background: var(--surface); border-radius: var(--r-ctl); padding: 10px 12px; display: grid; gap: 2px; box-shadow: var(--shadow); }
	.kv2 span { font-size: 11px; color: var(--text2); }
	pre { background: #1c1c1e; color: #f5f5f7; padding: 14px 16px; border-radius: 10px; overflow: auto; font-size: 12.5px; line-height: 1.5; margin: 0 0 12px; }
	code { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 0.92em; }
	.grid2c { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
	.res-h { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 8px; }
	.res-h .inp { max-width: 300px; }
	.op { border-top: 1px solid var(--sep); }
	.op:first-child { border-top: 0; }
	.op-h { width: 100%; display: grid; grid-template-columns: 64px auto 1fr; gap: 12px; align-items: center; padding: 10px 14px; border: 0; background: none; color: inherit; font: inherit; text-align: left; cursor: pointer; }
	.op-h:hover { background: var(--fill); }
	.op-h .p { white-space: nowrap; }
	.op-h .s { color: var(--text2); font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.m { font-size: 11px; font-weight: 700; text-align: center; padding: 3px 0; border-radius: 6px; background: var(--fill2); }
	.m-get { box-shadow: inset 3px 0 0 var(--st-nc); }
	.m-post { box-shadow: inset 3px 0 0 var(--st-conf); }
	.m-put, .m-patch { box-shadow: inset 3px 0 0 var(--st-agu); }
	.m-delete { box-shadow: inset 3px 0 0 var(--st-canc); }
	.op-b { padding: 4px 14px 16px 90px; display: grid; gap: 8px; }
	.tbl.mini td { padding: 6px 8px; font-size: 13px; vertical-align: top; }
	.tag-g { margin-top: 18px; }
	@media (max-width: 860px) {
		.docs { grid-template-columns: 1fr; }
		.dnav { position: static; height: auto; border-right: 0; border-bottom: 1px solid var(--sep); }
		nav { grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); }
		main { padding: 24px 16px 60px; }
		.kv2, .grid2c { grid-template-columns: 1fr; }
		.op-h { grid-template-columns: 56px 1fr; }
		.op-h .s { grid-column: 2; }
		.op-b { padding-left: 14px; }
	}
</style>
