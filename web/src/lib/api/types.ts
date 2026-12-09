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
