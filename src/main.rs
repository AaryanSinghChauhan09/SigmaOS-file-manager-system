// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! SigmaOS-file-manager-system — file manager CLI.
//!
//!   ls <dir>                     list directory (real fs)
//!   mkdir <dir> <name>           create directory
//!   rm <dir> <name>              delete file
//!   theme new <name> | theme list | theme use <name> | theme show
//!   win new "<title>" <x> <y> <w> <h> | win list | win focus <id> | win close <id>
//!   service start|stop|status
//!
//! State: $XDG_DATA_HOME/sigmaos/fms-{themes,windows}.json

use sigmaos_file_manager_system::config::Config;
use sigmaos_file_manager_system::file::FileManager;
use sigmaos_file_manager_system::service::Service;
use sigmaos_file_manager_system::theme::{Color, Theme, ThemeManager};
use sigmaos_file_manager_system::window::{Rect, WindowManager};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

macro_rules! p {
    ($($a:tt)*) => {{ let _ = writeln!(std::io::stdout().lock(), $($a)*); }};
}
macro_rules! ep {
    ($($a:tt)*) => {{ let _ = writeln!(std::io::stderr().lock(), $($a)*); }};
}

fn xdg() -> PathBuf {
    std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share")
        })
        .join("sigmaos")
}

fn hex_color(s: &str) -> Option<Color> {
    let s = s.trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Color::rgb(r, g, b))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        ep!("usage: file-manager-system ls|mkdir|rm|theme|win|service ...");
        return ExitCode::from(2);
    }
    let fail = |e: String| {
        ep!("error: {e}");
        ExitCode::FAILURE
    };
    let code = match args[0].as_str() {
        "ls" => {
            let dir = args.get(1).map(String::as_str).unwrap_or(".");
            let fm = FileManager::new(PathBuf::from(dir));
            match fm.list_directory() {
                Ok(files) => {
                    let mut files = files;
                    files.sort_by(|a, b| {
                        b.is_directory
                            .cmp(&a.is_directory)
                            .then(a.name.cmp(&b.name))
                    });
                    for f in &files {
                        let ty = if f.is_directory { "d" } else { "-" };
                        let hid = if f.is_hidden { "." } else { " " };
                        p!("{ty}{hid} {:>10} {}", f.size, f.name);
                    }
                    p!(
                        "-- {} entr{}",
                        files.len(),
                        if files.len() == 1 { "y" } else { "ies" }
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e.to_string()),
            }
        }
        "mkdir" => {
            let (Some(dir), Some(name)) = (args.get(1), args.get(2)) else {
                return ExitCode::from(2);
            };
            let _ = std::fs::create_dir_all(dir);
            let fm = FileManager::new(PathBuf::from(dir));
            match fm.create_directory(name) {
                Ok(()) => {
                    p!("created {dir}/{name}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e.to_string()),
            }
        }
        "rm" => {
            let (Some(dir), Some(name)) = (args.get(1), args.get(2)) else {
                return ExitCode::from(2);
            };
            let fm = FileManager::new(PathBuf::from(dir));
            match fm.delete_file(name) {
                Ok(()) => {
                    p!("removed {dir}/{name}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e.to_string()),
            }
        }
        "theme" => {
            let path = xdg().join("fms-themes.json");
            let mut tm = std::fs::read_to_string(&path)
                .ok()
                .and_then(|_| ThemeManager::load_from(&path).ok())
                .unwrap_or_default();
            let persist = |t: &ThemeManager| -> Result<(), String> {
                if let Some(p) = path.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                t.save_to(&path).map_err(|e| e.to_string())
            };
            match args.get(1).map(String::as_str) {
                Some("new") => {
                    let Some(name) = args.get(2) else {
                        return ExitCode::from(2);
                    };
                    let mut theme = Theme::new(name.clone());
                    // optional palette overrides --primary #rrggbb etc.
                    let mut pal = theme.palette.clone();
                    for (flag, slot) in [
                        ("--primary", 0),
                        ("--secondary", 1),
                        ("--background", 2),
                        ("--foreground", 3),
                        ("--accent", 4),
                    ] {
                        if let Some(v) = args
                            .iter()
                            .position(|a| a == flag)
                            .and_then(|p| args.get(p + 1))
                            .and_then(|s| hex_color(s))
                        {
                            match slot {
                                0 => pal.primary = v,
                                1 => pal.secondary = v,
                                2 => pal.background = v,
                                3 => pal.foreground = v,
                                _ => pal.accent = v,
                            }
                        }
                    }
                    theme.set_palette(pal);
                    tm.add_theme(theme);
                    match persist(&tm) {
                        Ok(()) => {
                            p!("created theme {name}");
                            ExitCode::SUCCESS
                        }
                        Err(e) => fail(e),
                    }
                }
                Some("list") | None => {
                    for t in tm.themes() {
                        let cur = if tm.current_theme_name() == Some(t.name.as_str()) {
                            "*"
                        } else {
                            " "
                        };
                        p!(
                            "{cur} {:<20} primary={} bg={}",
                            t.name,
                            t.palette.primary.to_hex(),
                            t.palette.background.to_hex()
                        );
                    }
                    p!("-- {} theme(s)", tm.theme_count());
                    ExitCode::SUCCESS
                }
                Some("use") => {
                    let Some(name) = args.get(2) else {
                        return ExitCode::from(2);
                    };
                    match tm.set_current_theme(name) {
                        Ok(()) => match persist(&tm) {
                            Ok(()) => {
                                p!("using {name}");
                                ExitCode::SUCCESS
                            }
                            Err(e) => fail(e),
                        },
                        Err(e) => fail(format!("{e}: {name}")),
                    }
                }
                Some("show") => match tm.get_current_theme() {
                    Some(t) => {
                        p!("theme: {}", t.name);
                        p!(
                            "  font: {} {}pt radius={}",
                            t.font_family,
                            t.font_size,
                            t.border_radius
                        );
                        p!(
                            "  primary={} secondary={} bg={} fg={} accent={}",
                            t.palette.primary.to_hex(),
                            t.palette.secondary.to_hex(),
                            t.palette.background.to_hex(),
                            t.palette.foreground.to_hex(),
                            t.palette.accent.to_hex()
                        );
                        ExitCode::SUCCESS
                    }
                    None => fail("no current theme".into()),
                },
                _ => ExitCode::from(2),
            }
        }
        "win" => {
            let path = xdg().join("fms-windows.json");
            let mut wm = std::fs::read_to_string(&path)
                .ok()
                .and_then(|_| WindowManager::load_from(&path).ok())
                .unwrap_or_default();
            let persist = |w: &WindowManager| -> Result<(), String> {
                if let Some(p) = path.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                w.save_to(&path).map_err(|e| e.to_string())
            };
            match args.get(1).map(String::as_str) {
                Some("new") => {
                    let (Some(title), Some(x), Some(y), Some(w_), Some(h)) = (
                        args.get(2),
                        args.get(3),
                        args.get(4),
                        args.get(5),
                        args.get(6),
                    ) else {
                        return ExitCode::from(2);
                    };
                    let (Ok(x), Ok(y), Ok(w_), Ok(h)) =
                        (x.parse(), y.parse(), w_.parse(), h.parse())
                    else {
                        return ExitCode::from(2);
                    };
                    let id = wm.create_window(
                        title[1..].trim_matches('"').to_string(),
                        Rect::new(x, y, w_, h),
                    );
                    match persist(&wm) {
                        Ok(()) => {
                            p!("window {id}: {title}");
                            ExitCode::SUCCESS
                        }
                        Err(e) => fail(e),
                    }
                }
                Some("list") | None => {
                    for w in wm.windows() {
                        let f = if w.focused { "*" } else { " " };
                        p!(
                            "{f} {:>3} {:<24} {}x{}+{}+{} {:?}",
                            w.id,
                            w.title,
                            w.rect.width,
                            w.rect.height,
                            w.rect.x,
                            w.rect.y,
                            w.state
                        );
                    }
                    p!(
                        "-- {} window(s), focused={:?}",
                        wm.window_count(),
                        wm.focused_window()
                    );
                    ExitCode::SUCCESS
                }
                Some("focus") => {
                    let Some(id) = args.get(2).and_then(|s| s.parse().ok()) else {
                        return ExitCode::from(2);
                    };
                    match wm.focus_window(id) {
                        Ok(()) => match persist(&wm) {
                            Ok(()) => {
                                p!("focused {id}");
                                ExitCode::SUCCESS
                            }
                            Err(e) => fail(e),
                        },
                        Err(e) => fail(format!("{e}: {id}")),
                    }
                }
                Some("close") => {
                    let Some(id) = args.get(2).and_then(|s| s.parse().ok()) else {
                        return ExitCode::from(2);
                    };
                    match wm.close_window(id) {
                        Ok(()) => match persist(&wm) {
                            Ok(()) => {
                                p!("closed {id}");
                                ExitCode::SUCCESS
                            }
                            Err(e) => fail(e),
                        },
                        Err(e) => fail(format!("{e}: {id}")),
                    }
                }
                _ => ExitCode::from(2),
            }
        }
        "service" => {
            let cfg = Config::default();
            let mut svc = Service::new(cfg);
            match args.get(1).map(String::as_str) {
                Some("start") => match svc.start() {
                    Ok(()) => {
                        p!("running");
                        ExitCode::SUCCESS
                    }
                    Err(e) => fail(e.to_string()),
                },
                Some("stop") => fail("service not running (one-shot CLI)".into()),
                Some("status") => {
                    p!("running={}", svc.is_running());
                    ExitCode::SUCCESS
                }
                _ => ExitCode::from(2),
            }
        }
        _ => {
            ep!("unknown command: {}", args[0]);
            ExitCode::from(2)
        }
    };
    code
}
