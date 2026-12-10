// Nomes das mensagens e status para as telas de Marketing.
export const KIND_LABEL: Record<string, string> = {
	reminder: 'Lembrete do horário',
	birthday: 'Aniversário',
	winback: 'Reconquista',
	care: 'Cuidados pós-serviço',
	return: 'Hora de voltar',
	welcome: 'Boas-vindas',
	online_invite: 'Convite para agendar online',
	package_expiring: 'Pacote vencendo',
	billing: 'Cobrança',
	review: 'Pedido de avaliação',
	receipt: 'Recibo',
	waitlist_offer: 'Vaga da lista de espera',
	commission_receipt: 'Recibo de comissão',
	booking: 'Reserva online',
	membership: 'Assinatura',
	inbox_reply: 'Resposta na conversa',
	assistant_reply: 'Assistente',
	report: 'Relatório por e-mail',
	deposit: 'Pedido de sinal'
};
export const kindLabel = (k: string) => KIND_LABEL[k] ?? k;

export const STATUS_LABEL: Record<string, string> = {
	queued: 'Na fila',
	sent: 'Enviada',
	delivered: 'Entregue',
	read: 'Lida',
	failed: 'Falhou',
	simulated: 'Simulada'
};
export const STATUS_DOT: Record<string, string> = {
	queued: 'var(--st-agu)',
	sent: 'var(--st-conf)',
	delivered: 'var(--st-conf)',
	read: 'var(--accent)',
	failed: 'var(--danger)',
	simulated: 'var(--text3, var(--text2))'
};
export const CHANNEL_LABEL: Record<string, string> = { whatsapp: 'WhatsApp', sms: 'SMS', email: 'E-mail' };

export const UNIT_LABEL: Record<string, string> = {
	hours_before: 'horas antes do horário',
	hours_after: 'horas depois do atendimento',
	days_before: 'dias antes de vencer',
	days_after: 'dias depois da visita',
	days_without: 'dias sem visita',
	every_days: 'em dias, entre um aviso e outro'
};

// Valores de exemplo da prévia (iguais aos do servidor).
export const SAMPLE: Record<string, string> = {
	nome: 'Beatriz',
	servico: 'Corte feminino',
	profissional: 'Ana',
	data: '12/12',
	hora: '14:30',
	pacote: 'Escova 10 sessões',
	sessoes: '3 sessões',
	valor: 'R$ 85,00',
	cuidados: 'Evite lavar o cabelo nas próximas 48 horas.'
};
export function preview(template: string, kind: string, salon: string): string {
	const link = kind === 'reminder' ? 'https://mayascontrol.com.br/horario/…' : kind === 'review' ? 'https://mayascontrol.com.br/avaliar/…' : 'https://mayascontrol.com.br/s/seu-salao';
	const vals: Record<string, string> = { ...SAMPLE, salao: salon, link };
	return template.replace(/\{([a-z]+)\}/g, (_, k: string) => vals[k] ?? '');
}
