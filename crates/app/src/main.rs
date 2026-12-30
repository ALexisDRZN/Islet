#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Islet: isla flotante para Windows. Ver DISENO.md.
mod activity;
mod activity_b;
mod app;
mod buddy;
mod cli;
mod clock;
mod demo;
mod demo_b;
mod desk;
mod drop;
mod field;
mod fmt;
mod front;
mod hub;
mod hud;
mod os;
mod parse;
mod place;
mod probe;
mod services;
mod services_b;
mod shell;
mod state;
mod state_b;
mod style;
mod theme;
mod ui;
mod views;
mod voice_b;
mod widget_data;
mod window;

use std::process::ExitCode;

fn options(args: &[String]) -> Result<window::Options, String> {
    let mut o = window::Options { exit_after: None, probe: None };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--exit-after" => o.exit_after = Some(it.next().and_then(|v| v.parse().ok()).filter(|v: &f32| (0.0..=86_400.0).contains(v)).ok_or("--exit-after necesita segundos")?),
            "--probe" => o.probe = Some(it.next().ok_or("--probe necesita un archivo")?.into()),
            _ => return Err(format!("opción desconocida: {a}\n\n{}", cli::HELP)),
        }
    }
    Ok(o)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // El ayudante que mide FPS es este mismo programa, elevado y sin nada más encendido.
    if args.first().is_some_and(|a| a == islet_live::fps::HELPER_ARG) {
        std::process::exit(islet_live::fps::helper_main(&args[1..]));
    }
    if !args.is_empty() {
        os::attach_console();
    }
    let r = match args.first().map(String::as_str) {
        Some("agent") => cli::agent(&args[1..]),
        Some("--shot") => cli::shot(&args[1..]),
        Some("--help" | "-h" | "help") => {
            println!("{}", cli::HELP);
            Ok(())
        }
        _ => {
            let r = options(&args).and_then(|o| window::run(o).map_err(|e| format!("Islet no pudo abrir: {}", e.message())));
            if r.is_ok() {
                window::end();
            }
            r
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
