/** Tipos da API usados pelo front (espelham os esquemas do OpenAPI). */

export type Action = 'access' | 'create' | 'edit' | 'delete' | 'view_all' | 'special';
export type Module =
	| 'agenda' | 'clients' | 'catalog' | 'sales' | 'packages' | 'finance' | 'cash'
	| 'commissions' | 'team' | 'stock' | 'marketing' | 'reports' | 'settings' | 'audit';
export type Matrix = Partial<Record<Module, Action[]>>;

export type Preferences = { theme: 'auto' | 'light' | 'dark'; density: 'comfortable' | 'compact'; light_mode: boolean };

export type User = {
	id: string; tenant_id: string; email: string; full_name: string; role: string;
	phone: string | null; active: boolean; access_profile_id: string | null;
	permissions_override: Matrix | null; preferences: Preferences; last_login_at: string | null;
	created_at: string; version: number;
};

export type Company = {
	id: string; slug: string; status: string; name: string; legal_name: string | null;
	document: string | null; phone: string | null; email: string | null;
	address: Record<string, string>; business_type: string; currency: string; country: string;
	locale: string; timezone: string; default_theme: string; default_density: string;
	accent_color: string; onboarding: Record<string, string>; trial_ends_at: string | null; version: number;
};

export type Unit = { id: string; name: string; timezone: string | null };

export type Me = {
	user: User; tenant: Company; professional_id: string | null; is_owner: boolean;
	permissions: Matrix; unread_notifications: number; units: Unit[];
};

export type Interval = { start: number; end: number };
export type Professional = {
	id: string; unit_id: string; user_id: string | null; display_name: string;
	takes_appointments: boolean; bookable_online: boolean; is_partner: boolean;
	receives_commission: boolean; is_stockist: boolean; active: boolean;
	phone: string | null; email: string | null; document: string | null; color: string; bio: string;
	sort_order: number; schedule: { days: Interval[][] }; created_at: string; version: number;
};

export type AccessProfile = { id: string; name: string; base_role: string; matrix: Matrix; is_system: boolean; version: number };

export type AuditEntry = {
	id: string; actor_id: string | null; actor_name: string | null; action: string; entity_type: string;
	entity_id: string | null; before: unknown; after: unknown; occurred_at: string;
};

export type Notification = { id: string; event: string; title: string; body: string; link: string | null; read_at: string | null; created_at: string };

export type Address = { cep?: string; street?: string; number?: string; complement?: string; district?: string; city?: string; state?: string };

export type Client = {
	id: string; full_name: string; nickname: string | null; phone: string | null; phone2: string | null;
	email: string | null; birthday: string | null; gender: string | null; document: string | null; rg: string | null;
	address: Address; instagram: string | null; facebook: string | null; profession: string | null;
	referred_by_id: string | null; guardian_id: string | null; tags: string[]; default_discount_bp: number;
	notes: string; origin: string; blocked: boolean; anonymized_at: string | null; created_at: string; version: number;
};
export type Balances = { credit_cents: number; cashback_cents: number; debt_cents: number };
export type ClientMetrics = {
	days_since_last_visit: number | null; visits: number; revenue_cents: number; average_ticket_cents: number;
	cancellation_rate_bp: number; return_rate_bp: number;
};
export type Note = { id: string; author_id: string | null; author_name: string | null; body: string; pinned: boolean; created_at: string };
export type Sheet = {
	id: string; professional_id: string | null; professional_name: string | null; title: string; formula: string;
	products: { name: string; qty: string }[]; processing_minutes: number | null; notes: string; applied_on: string; version: number;
};
export type ConsentState = { purpose: string; label: string; granted: boolean };
export type ClientDetail = Client & {
	balances: Balances; metrics: ClientMetrics; dependents: Client[]; guardian: Client | null; referred_by: Client | null;
	last_sheet: Sheet | null; pinned_notes: Note[]; consents: ConsentState[];
};
export type LedgerRow = { id: string; wallet: 'credit' | 'cashback' | 'debt'; amount_cents: number; expires_on: string | null; reason: string; source_type: string | null; created_at: string };
export type FileRow = { id: string; kind: string; name: string; content_type: string; size_bytes: number; created_at: string };
export type DuplicatePair = { a: Client; b: Client; reasons: string[] };
export type ImportReport = { created: number; skipped_duplicates: number; errors: { row: number; message: string }[] };
