mod apps;
mod ipc;
mod matcher;
mod render;
mod ui;

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut query = String::new();
    let mut dump: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-q" | "--query" => {
                if let Some(value) = args.next() {
                    query = value;
                }
            }
            "--dump" => {
                dump = args.next();
            }
            "--list" => {
                for entry in apps::load() {
                    println!("{}", entry.name);
                }
                return ExitCode::SUCCESS;
            }
            "-h" | "--help" => {
                println!(
                    "mlauncher [-q <texto>]\n\nLauncher de aplicativos (layer-shell) para a Waybar."
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("mlauncher: argumento desconhecido: {other}");
                return ExitCode::FAILURE;
            }
        }
    }

    if let Some(path) = dump {
        let entries = apps::load();
        let filtered = matcher::filter(&query, &entries);
        let list: Vec<&apps::AppEntry> = filtered.iter().map(|&i| &entries[i]).collect();
        let mut pixmap = tiny_skia::Pixmap::new(render::WIDTH, render::HEIGHT).unwrap();
        render::Renderer::new().draw(&mut pixmap, &query, &list, 0, 0);
        if let Err(err) = pixmap.save_png(&path) {
            eprintln!("mlauncher: cannot write {path}: {err}");
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }

    // A second invocation toggles the running instance instead of opening
    // another layer surface.
    if ipc::try_toggle() {
        return ExitCode::SUCCESS;
    }

    let listener = ipc::bind_listener();
    let result = ui::run(query, listener);
    ipc::cleanup();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("mlauncher: {err}");
            ExitCode::FAILURE
        }
    }
}
