//! Binario desktop: tutto l'avvio sta in `lib.rs`, condiviso con l'app mobile.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    h6022_app_lib::run()
}
