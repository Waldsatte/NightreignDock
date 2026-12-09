#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 2 && args[1] == "--scan" {
        return nrd_lib::debug_scan(&args[2]);
    }
    if args.len() > 2 && args[1] == "--add-revenant" {
        return nrd_lib::debug_add_revenant(&args[2]);
    }
    if args.len() > 2 && args[1] == "--regtest" {
        return nrd_lib::debug_regtest(&args[2..]);
    }
    if args.len() > 3 && args[1] == "--fmerge" {
        return nrd_lib::debug_fmerge(&args[2..]);
    }
    if args.len() > 2 && args[1] == "--merge" {
        return nrd_lib::debug_merge(&args[2]);
    }
    if args.len() > 2 && args[1] == "--adopt" {
        return nrd_lib::debug_adopt(&args[2]);
    }
    nrd_lib::run()
}
