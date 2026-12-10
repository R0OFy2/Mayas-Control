/* tslint:disable */
/* eslint-disable */

/**
 * Relógio lógico híbrido do aparelho.
 */
export class SyncClock {
    free(): void;
    [Symbol.dispose](): void;
    last(): string;
    /**
     * `device` é o UUID do aparelho; `last` o último relógio gravado ("" se não houver).
     */
    constructor(device: string, last: string);
    /**
     * Incorpora um relógio recebido do servidor.
     */
    recv(now_ms: number, remote: string): string;
    /**
     * Marca um evento local. `now_ms` vem de `Date.now()`.
     */
    tick(now_ms: number): string;
}

/**
 * Totais da comanda (mesma conta da venda no servidor). Entrada: JSON de
 * linhas `{gross_cents, discount_cents, courtesy}`.
 */
export function sale_totals_json(lines: string, general_discount_cents: number): string;

/**
 * O horário novo bate com algum atendimento do dia da profissional?
 * `busy` = JSON dos itens dela no dia. Cancelados e faltas não ocupam.
 */
export function slot_clash_json(busy: string, start_min: number, duration_min: number, offset_min: number, pause_min: number): boolean;

/**
 * Ordena operações (JSON de `Op[]`) na ordem em que o servidor aplica.
 */
export function sort_ops_json(ops: string): string;

/**
 * A mudança de status é permitida pelo fluxo da agenda?
 */
export function status_can_change(from: string, to: string): boolean;

/**
 * Motivo do conflito se o status do servidor já não aceita a mudança feita
 * offline; texto vazio = pode aplicar.
 */
export function status_conflict_text(server: string, wanted: string): string;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_syncclock_free: (a: number, b: number) => void;
    readonly sale_totals_json: (a: number, b: number, c: number, d: number) => void;
    readonly slot_clash_json: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => void;
    readonly sort_ops_json: (a: number, b: number, c: number) => void;
    readonly status_can_change: (a: number, b: number, c: number, d: number) => number;
    readonly status_conflict_text: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly syncclock_last: (a: number, b: number) => void;
    readonly syncclock_new: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly syncclock_recv: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly syncclock_tick: (a: number, b: number, c: number) => void;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_add_to_stack_pointer: (a: number) => number;
    readonly __wbindgen_export: (a: number, b: number) => number;
    readonly __wbindgen_export2: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_export3: (a: number, b: number, c: number) => void;
    readonly __wbindgen_export4: (a: number) => void;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
