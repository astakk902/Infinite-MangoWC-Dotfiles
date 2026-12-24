mod eye;
mod pointer;
mod ui;

use std::process::ExitCode;

use eye::{EyeRenderer, Palette};
use tiny_skia::Pixmap;
use ui::Options;

fn print_help() {
    println!(
        "ascii-eye — olho em ASCII no wallpaper que segue o mouse\n\n\
         Uso:\n  \
           ascii-eye [opções]\n\n\
         Opções:\n  \
           --font-size <px>   tamanho da fonte (padrão: 18)\n  \
           --cols <n>         colunas de caracteres (padrão: 86)\n  \
           --rows <n>         linhas de caracteres (padrão: 27)\n  \
           --dump <arquivo>   desenha um quadro para PNG e sai (sem Wayland)\n  \
           --gaze <x,y>       direção do olhar para --dump, entre -1 e 1\n  \
           --open <0..1>      abertura da pálpebra para --dump (padrão: 1)\n  \
           -h, --help         mostra esta ajuda\n\n\
         O widget usa layer-shell na camada bottom e acompanha o cursor via\n\
         IPC do Mango (`get cursorpos`)."
    );
}

fn parse_pair(value: &str) -> Option<(f32, f32)> {
    let (x, y) = value.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

fn main() -> ExitCode {
    let mut opts = Options {
        font_size: 18.0,
        cols: 86,
        rows: 27,
    };
    let mut dump: Option<String> = None;
    let mut gaze = (0.0f32, 0.0f32);
    let mut openness = 1.0f32;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--font-size" => {
                let Some(value) = args.next() else {
                    eprintln!("ascii-eye: --font-size exige um valor");
                    return ExitCode::FAILURE;
                };
                match value.parse::<f32>() {
                    Ok(v) if v >= 6.0 && v <= 80.0 => opts.font_size = v,
                    _ => {
                        eprintln!("ascii-eye: --font-size inválido: {value}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--cols" => {
                let Some(value) = args.next() else {
                    eprintln!("ascii-eye: --cols exige um valor");
                    return ExitCode::FAILURE;
                };
                match value.parse::<usize>() {
                    Ok(v) if v >= 16 => opts.cols = v,
                    _ => {
                        eprintln!("ascii-eye: --cols inválido: {value}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--rows" => {
                let Some(value) = args.next() else {
                    eprintln!("ascii-eye: --rows exige um valor");
                    return ExitCode::FAILURE;
                };
                match value.parse::<usize>() {
                    Ok(v) if v >= 6 => opts.rows = v,
                    _ => {
                        eprintln!("ascii-eye: --rows inválido: {value}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--dump" => {
                let Some(value) = args.next() else {
                    eprintln!("ascii-eye: --dump exige um caminho");
                    return ExitCode::FAILURE;
                };
                dump = Some(value);
            }
            "--gaze" => {
                let Some(value) = args.next() else {
                    eprintln!("ascii-eye: --gaze exige x,y");
                    return ExitCode::FAILURE;
                };
                let Some(pair) = parse_pair(&value) else {
                    eprintln!("ascii-eye: --gaze inválido: {value}");
                    return ExitCode::FAILURE;
                };
                gaze = pair;
            }
            "--open" => {
                let Some(value) = args.next() else {
                    eprintln!("ascii-eye: --open exige um valor");
                    return ExitCode::FAILURE;
                };
                match value.parse::<f32>() {
                    Ok(v) => openness = v.clamp(0.1, 1.0),
                    Err(_) => {
                        eprintln!("ascii-eye: --open inválido: {value}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "-h" | "--help" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("ascii-eye: argumento desconhecido: {other}");
                return ExitCode::FAILURE;
            }
        }
    }

    if let Some(path) = dump {
        let mut renderer = EyeRenderer::new(opts.font_size, opts.cols, opts.rows);
        let (w, h) = renderer.natural_size();
        let Some(mut pixmap) = Pixmap::new(w, h) else {
            eprintln!("ascii-eye: não foi possível criar pixmap {w}x{h}");
            return ExitCode::FAILURE;
        };
        let gx = gaze.0.clamp(-1.0, 1.0);
        let gy = gaze.1.clamp(-1.0, 1.0);
        renderer.draw(&mut pixmap, (gx, gy), openness, &Palette::load());
        if let Err(err) = pixmap.save_png(&path) {
            eprintln!("ascii-eye: não foi possível escrever {path}: {err}");
            return ExitCode::FAILURE;
        }
        println!("{w}x{h} -> {path}");
        return ExitCode::SUCCESS;
    }

    match ui::run(opts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("ascii-eye: {err}");
            ExitCode::FAILURE
        }
    }
}
