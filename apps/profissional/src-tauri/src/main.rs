//! App Profissional (desktop, para testar). No celular a entrada é `run()` de `lib.rs`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    mayas_profissional_lib::run();
}
