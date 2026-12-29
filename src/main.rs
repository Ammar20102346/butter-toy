use std::io::ErrorKind;
use std::path::PathBuf;

use butter_toy::app::{self, AppOptions};
use butter_toy::config::Config;
use butter_toy::ipc;
use butter_toy::physics::{Mode, Skin};
use butter_toy::preview::{self, PreviewState};

const HELP: &str = "\
butter-toy — a soft, squishy butter companion for Hyprland/Wayland

USAGE:
    butter-toy [run] [OPTIONS]        Run on the active monitor
    butter-toy toggle [OPTIONS]       Toggle the toy (starts it if not running)
    butter-toy summon | hide          Wake / tuck (or dismiss on-demand)
    butter-toy skin <NAME|next|prev>  Change skin while running
    butter-toy mute [on|off|toggle]   Mute or unmute sound (remembered)
    butter-toy mode <MODE>            Switch on-demand / persistent at runtime
    butter-toy status                 Print the running instance's state
    butter-toy quit                   Quit the running instance
    butter-toy preview --out FILE     Render an offline preview PNG

RUN OPTIONS:
    --mode on-demand|persistent       Override config mode for this launch
    --skin classic|minimal|melty      Override config skin for this launch
    --muted                           Start muted (overrides config)
    --volume 0.0..1.0                 Override effect volume for this launch
    --idle-tuck SECS                  Persistent mode: rest after SECS idle
    --output NAME                     Bind to a wl_output (default: active monitor)
    --awake                           Persistent mode: start visible instead of resting

PREVIEW OPTIONS:
    --skin NAME                       classic (default), minimal, melty
    --state STATE                     idle, press, drag, fly, rest, waking, happy, jelly, whirl, menu
    --menu                            Open the context menu in the preview
    --out FILE                        Output PNG (default: butter-toy-preview.png)

CONFIG:
    ~/.config/butter-toy/config.toml  (override path with BUTTER_TOY_CONFIG)
    Keys: mode, skin, sound, volume, idle_tuck_secs, output

Examples:
    butter-toy toggle                 # bind this to a Hyprland key
    butter-toy run                    # for persistent mode autostart
    butter-toy skin next
    butter-toy mute toggle
";

#[derive(Default, Debug)]
struct Overrides {
    mode: Option<Mode>,
    skin: Option<Skin>,
    sound: Option<bool>,
    volume: Option<f32>,
    idle_tuck_secs: Option<f64>,
    output: Option<String>,
    awake: bool,
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("butter-toy: {e}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(first) = args.first().map(String::as_str) else {
        return launch(Overrides::default(), false);
    };
    match first {
        "-h" | "--help" | "help" => {
            print!("{HELP}");
            Ok(())
        }
        "-V" | "--version" | "version" => {
            println!("butter-toy {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "run" => {
            let ov = parse_run_options(&args[1..])?;
            let awake = ov.awake;
            launch(ov, awake)
        }
        "toggle" => {
            let ov = parse_run_options(&args[1..])?;
            let socket = Config::socket_path();
            match ipc::send_command(&socket, "toggle") {
                Ok(reply) => {
                    if !reply.is_empty() && reply.starts_with("error") {
                        return Err(reply);
                    }
                    Ok(())
                }
                Err(e) if not_running(&e) => {
                    let _ = std::fs::remove_file(&socket);
                    launch(ov, true)
                }
                Err(e) => Err(format!("cannot reach {}: {e}", socket.display())),
            }
        }
        "summon" | "wake" => client_simple("summon"),
        "hide" | "rest" | "dismiss" => client_simple("hide"),
        "quit" | "exit" => client_simple("quit"),
        "status" => client_simple("status"),
        "skin" => {
            let arg = args.get(1).ok_or("usage: butter-toy skin <classic|minimal|melty|next|prev>")?;
            let lower = arg.to_ascii_lowercase();
            if lower != "next" && lower != "prev" && lower != "previous" && Skin::parse(&lower).is_none() {
                return Err(format!("unknown skin {arg:?}"));
            }
            client_simple(&format!("skin {lower}"))
        }
        "mute" => match args.get(1).map(|s| s.to_ascii_lowercase()) {
            None => client_simple("mute toggle"),
            Some(v) if ["on", "off", "toggle", "true", "false", "1", "0"].contains(&v.as_str()) => {
                client_simple(&format!("mute {v}"))
            }
            Some(v) => Err(format!("unknown mute value {v:?}")),
        },
        "unmute" => client_simple("mute off"),
        "toggle-mute" => client_simple("mute toggle"),
        "mode" => {
            let arg = args.get(1).ok_or("usage: butter-toy mode <on-demand|persistent>")?;
            let mode = Mode::parse(arg).ok_or_else(|| format!("unknown mode {arg:?}"))?;
            client_simple(&format!("mode {}", mode.name()))
        }
        "preview" => preview_main(&args[1..]),
        other => Err(format!("unknown command {other:?}\n\n{HELP}")),
    }
}

fn not_running(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused)
}

fn client_simple(command: &str) -> Result<(), String> {
    let socket = Config::socket_path();
    match ipc::send_command(&socket, command) {
        Ok(reply) => {
            if !reply.is_empty() {
                println!("{reply}");
            }
            Ok(())
        }
        Err(e) if not_running(&e) => Err("butter-toy is not running".into()),
        Err(e) => Err(format!("cannot reach {}: {e}", socket.display())),
    }
}

fn parse_run_options(args: &[String]) -> Result<Overrides, String> {
    let mut ov = Overrides::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let (key, inline_val) = match arg.split_once('=') {
            Some((k, v)) => (k, Some(v.to_string())),
            None => (arg, None),
        };
        let value = |i: &mut usize| -> Result<String, String> {
            if let Some(v) = inline_val.clone() {
                return Ok(v);
            }
            *i += 1;
            args.get(*i).cloned().ok_or_else(|| format!("{key} needs a value"))
        };
        match key {
            "--mode" => {
                let v = value(&mut i)?;
                ov.mode = Some(Mode::parse(&v).ok_or_else(|| format!("unknown mode {v:?}"))?);
            }
            "--skin" => {
                let v = value(&mut i)?;
                ov.skin = Some(Skin::parse(&v).ok_or_else(|| format!("unknown skin {v:?}"))?);
            }
            "--muted" | "--no-sound" => ov.sound = Some(false),
            "--sound" => ov.sound = Some(true),
            "--volume" => {
                let v = value(&mut i)?;
                let vol: f32 = v.parse().map_err(|_| format!("invalid volume {v:?}"))?;
                if !vol.is_finite() || !(0.0..=1.0).contains(&vol) {
                    return Err("volume must be between 0.0 and 1.0".into());
                }
                ov.volume = Some(vol);
            }
            "--idle-tuck" => {
                let v = value(&mut i)?;
                let secs: f64 = v.parse().map_err(|_| format!("invalid idle-tuck value {v:?}"))?;
                if !secs.is_finite() || secs < 0.0 {
                    return Err("--idle-tuck must be zero or positive".into());
                }
                ov.idle_tuck_secs = Some(secs);
            }
            "--output" => {
                let v = value(&mut i)?;
                ov.output = if v.is_empty() || v.eq_ignore_ascii_case("auto") { None } else { Some(v) };
            }
            "--awake" => ov.awake = true,
            _ => return Err(format!("unknown option {arg:?}\n\n{HELP}")),
        }
        i += 1;
    }
    Ok(ov)
}

fn launch(ov: Overrides, start_awake: bool) -> Result<(), String> {
    let path = Config::path();
    let (mut cfg, warnings) = Config::load(&path);
    for w in warnings {
        eprintln!("butter-toy: {w}");
    }
    if let Some(m) = ov.mode {
        cfg.mode = m;
    }
    if let Some(s) = ov.skin {
        cfg.skin = s;
    }
    if let Some(sound) = ov.sound {
        cfg.sound = sound;
    }
    if let Some(v) = ov.volume {
        cfg.volume = v;
    }
    if let Some(secs) = ov.idle_tuck_secs {
        cfg.idle_tuck_secs = secs;
    }
    if let Some(o) = ov.output {
        cfg.output = Some(o);
    }
    let opts = AppOptions {
        config_path: path,
        sound_on: cfg.sound,
        idle_tuck_secs: cfg.idle_tuck_secs,
        output: cfg.output.clone(),
        hit_margin: cfg.hit_margin,
        start_awake: start_awake || ov.awake,
    };
    let mode = cfg.mode;
    let skin = cfg.skin;
    app::run(opts, &cfg, mode, skin)
}

fn preview_main(args: &[String]) -> Result<(), String> {
    let mut skin = Skin::Classic;
    let mut state = PreviewState::Idle;
    let mut menu = false;
    let mut out = PathBuf::from("butter-toy-preview.png");
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let (key, inline_val) = match arg.split_once('=') {
            Some((k, v)) => (k, Some(v.to_string())),
            None => (arg, None),
        };
        let value = |i: &mut usize| -> Result<String, String> {
            if let Some(v) = inline_val.clone() {
                return Ok(v);
            }
            *i += 1;
            args.get(*i).cloned().ok_or_else(|| format!("{key} needs a value"))
        };
        match key {
            "--skin" => {
                let v = value(&mut i)?;
                skin = Skin::parse(&v).ok_or_else(|| format!("unknown skin {v:?}"))?;
            }
            "--state" => {
                let v = value(&mut i)?;
                state = PreviewState::parse(&v).ok_or_else(|| format!("unknown preview state {v:?}"))?;
                if state == PreviewState::Menu {
                    menu = true;
                }
            }
            "--menu" => menu = true,
            "--out" | "-o" => out = PathBuf::from(value(&mut i)?),
            _ => return Err(format!("unknown preview option {arg:?}")),
        }
        i += 1;
    }
    preview::generate(skin, state, menu, &out)?;
    println!("wrote {}", out.display());
    Ok(())
}
