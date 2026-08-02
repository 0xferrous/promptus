use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;
use gpui::{App, AppContext as _};
use gpui_platform::application;
use promptusd::{server, ui};

#[derive(Parser)]
#[command(name = "promptusd", about = "GPUI renderer daemon for Promptus")]
struct Args {
    #[arg(long)]
    socket: Option<PathBuf>,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let socket = args.socket.unwrap_or_else(default_socket);
    let (tx, rx) = async_channel::bounded(64);
    let _server = server::spawn(socket.clone(), tx)?;
    eprintln!("promptusd: listening on {}", socket.display());

    application().run(move |cx: &mut App| {
        cx.new(|cx| ui::Coordinator::new(rx, cx));
        cx.activate(true);
    });
    Ok(())
}

fn default_socket() -> PathBuf {
    let uid = unsafe { libc::geteuid() };
    let directory = std::env::var_os("XDG_RUNTIME_DIR")
        .map(|path| PathBuf::from(path).join("promptus"))
        .unwrap_or_else(|| PathBuf::from(format!("/tmp/promptus-{uid}")));
    directory.join("promptusd.sock")
}
