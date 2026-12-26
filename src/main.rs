use ruster::scan::ScanEnv;
use ruster::server::{self, CoreState};
use ruster::VERSION;
use std::env;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Debug)]
struct Cli {
    port: u16,
    data_dir: Option<PathBuf>,
    no_window: bool,
    no_open: bool,
}

#[derive(Debug)]
enum Action {
    Run(Cli),
    Help,
    Version,
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Action, String> {
    let mut port: u16 = env::var("RUSTER_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3000);
    let mut data_dir = None;
    let mut no_window = false;
    let mut no_open = false;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Action::Help),
            "-V" | "--version" => return Ok(Action::Version),
            "--no-window" => no_window = true,
            "--no-open" => no_open = true,
            "--port" | "-p" => {
                let value = iter.next().ok_or("--port needs a number from 1 to 65535")?;
                port = value
                    .parse::<u16>()
                    .ok()
                    .filter(|value| *value != 0)
                    .ok_or("--port needs a number from 1 to 65535")?;
            }
            "--data-dir" => {
                let value = iter.next().ok_or("--data-dir needs a folder path")?;
                data_dir = Some(PathBuf::from(value));
            }
            other => {
                if let Some(value) = other.strip_prefix("--port=") {
                    port = value
                        .parse::<u16>()
                        .ok()
                        .filter(|value| *value != 0)
                        .ok_or("--port needs a number from 1 to 65535")?;
                } else if let Some(value) = other.strip_prefix("--data-dir=") {
                    data_dir = Some(PathBuf::from(value));
                } else {
                    return Err(format!("Unknown option: {other}"));
                }
            }
        }
    }
    Ok(Action::Run(Cli {
        port,
        data_dir,
        no_window,
        no_open,
    }))
}

fn default_data_dir() -> PathBuf {
    if let Some(custom) = env::var_os("RUSTER_HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(custom);
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("ruster");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library/Application Support")
                .join("ruster");
        }
    }
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(xdg).join("ruster");
    }
    if let Some(home) = env::var_os("HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(home).join(".config/ruster");
    }
    PathBuf::from("ruster-data")
}

fn print_help() {
    println!(
        "Ruster {VERSION}\n\
         Every installed game. One fast index.\n\n\
         USAGE:\n\
           ruster [OPTIONS]\n\n\
         OPTIONS:\n\
           -p, --port <PORT>       Local dashboard port (default 3000)\n\
               --data-dir <DIR>    Config and index folder (default: platform config folder)\n\
               --no-window         Do not open the native window\n\
               --no-open           Do not open the default browser\n\
           -h, --help              Show this help\n\
           -V, --version           Show the version"
    );
}

#[cfg(target_os = "linux")]
fn open_browser(url: &str) {
    if env::var_os("DISPLAY").is_none() && env::var_os("WAYLAND_DISPLAY").is_none() {
        eprintln!("No desktop session detected. Open {url} in a browser.");
        return;
    }
    spawn_detached("xdg-open", &[url]);
}

#[cfg(target_os = "macos")]
fn open_browser(url: &str) {
    spawn_detached("open", &[url]);
}

#[cfg(target_os = "windows")]
fn open_browser(url: &str) {
    spawn_detached("cmd", &["/C", "start", "", url]);
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn open_browser(url: &str) {
    eprintln!("Open {url} in a browser.");
}

fn spawn_detached(program: &str, args: &[&str]) {
    if let Err(err) = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        eprintln!("Could not open the default browser ({err}). Open the URL above manually.");
    }
}

fn main() {
    let cli = match parse_args(env::args().skip(1)) {
        Ok(Action::Help) => {
            print_help();
            return;
        }
        Ok(Action::Version) => {
            println!("ruster {VERSION}");
            return;
        }
        Ok(Action::Run(cli)) => cli,
        Err(message) => {
            eprintln!("ruster: {message}\nTry `ruster --help`.");
            std::process::exit(2);
        }
    };

    let data_dir = cli.data_dir.unwrap_or_else(default_data_dir);
    let state = Arc::new(Mutex::new(CoreState::load(
        data_dir.clone(),
        ScanEnv::from_system(),
    )));
    let server = match server::start(cli.port, Arc::clone(&state)) {
        Ok(server) => server,
        Err(err) => {
            eprintln!(
                "ruster: could not listen on 127.0.0.1:{} ({err}). Try another port with --port.",
                cli.port
            );
            std::process::exit(1);
        }
    };
    let url = server.url().to_string();
    println!("Ruster {VERSION} is running at {url}");
    println!("Index folder: {}", data_dir.display());

    #[cfg(feature = "native-window")]
    if !cli.no_window {
        match ruster::window::run(&url) {
            Ok(()) => return,
            Err(err) => {
                eprintln!("Native window unavailable ({err}); trying the default browser.");
            }
        }
    }

    if !cli.no_open {
        open_browser(&url);
    }

    loop {
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_and_flags_parse_in_any_order() {
        let action = parse_args([
            "--no-window".to_string(),
            "--port".to_string(),
            "4123".to_string(),
            "--no-open".to_string(),
            "--data-dir=/tmp/ruster-x".to_string(),
        ])
        .unwrap();
        match action {
            Action::Run(cli) => {
                assert_eq!(cli.port, 4123);
                assert!(cli.no_window);
                assert!(cli.no_open);
                assert_eq!(cli.data_dir, Some(PathBuf::from("/tmp/ruster-x")));
            }
            _ => panic!("expected run action"),
        }
    }

    #[test]
    fn duplicate_port_uses_the_last_value() {
        let action = parse_args(
            ["--port", "3000", "--port", "3100"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        match action {
            Action::Run(cli) => assert_eq!(cli.port, 3100),
            _ => panic!("expected run action"),
        }
    }

    #[test]
    fn zero_port_is_rejected() {
        let err = parse_args(["--port".to_string(), "0".to_string()]).unwrap_err();
        assert!(err.contains("1 to 65535"));
    }
}
