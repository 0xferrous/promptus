use std::{
    fs,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use promptus_core::{
    CORE_CATALOG, ClientMessage, Hello, Limits, PROTOCOL_VERSION, ServerMessage, SurfaceDocument,
    validate_surface,
    wire::{read_frame, write_frame},
};

#[derive(Parser)]
#[command(
    name = "promptus",
    about = "Validate and present Promptus interaction documents"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Validate {
        document: PathBuf,
    },
    Present {
        document: PathBuf,
        #[arg(long)]
        socket: Option<PathBuf>,
    },
    Demo {
        scenario: Scenario,
        #[arg(long)]
        socket: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Scenario {
    Permission,
    Destructive,
    CommandReview,
    Form,
    Chooser,
    Progress,
    Notification,
    Indicator,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Validate { document } => {
            let surface = load(&document)?;
            validate(&surface)?;
            println!(
                "valid: {} revision {}",
                surface.surface_id, surface.revision
            );
        }
        Command::Present { document, socket } => present(load(&document)?, socket)?,
        Command::Demo { scenario, socket } => {
            let name = match scenario {
                Scenario::Permission => "permission.json",
                Scenario::Destructive => "destructive.json",
                Scenario::CommandReview => "command-review.json",
                Scenario::Form => "form.json",
                Scenario::Chooser => "chooser.json",
                Scenario::Progress => "progress.json",
                Scenario::Notification => "notification.json",
                Scenario::Indicator => "indicator.json",
            };
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures")
                .join(name);
            present(load(&path)?, socket)?;
        }
    }
    Ok(())
}

fn load(path: &Path) -> Result<SurfaceDocument> {
    let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))
}

fn validate(surface: &SurfaceDocument) -> Result<()> {
    if let Err(errors) = validate_surface(surface, &Limits::default()) {
        for error in &errors {
            eprintln!("{error}");
        }
        bail!("surface failed validation with {} error(s)", errors.len());
    }
    Ok(())
}

fn present(surface: SurfaceDocument, socket: Option<PathBuf>) -> Result<()> {
    validate(&surface)?;
    let wait_for_outcome = surface.mode == promptus_core::SurfaceMode::ImmutableInteraction;
    let socket = socket.unwrap_or_else(default_socket);
    let mut stream = match UnixStream::connect(&socket) {
        Ok(stream) => stream,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            eprintln!(
                "promptus: no daemon at {}; serving this request in-process",
                socket.display()
            );
            for response in promptusd::run_embedded(surface)? {
                println!("{}", serde_json::to_string_pretty(&response)?);
            }
            return Ok(());
        }
        Err(error) => {
            return Err(error).with_context(|| format!("connect to {}", socket.display()));
        }
    };
    write_frame(
        &mut stream,
        &ClientMessage::Hello(Hello {
            protocol_versions: vec![PROTOCOL_VERSION],
            catalog_ids: vec![CORE_CATALOG.into()],
        }),
    )?;
    match read_frame::<ServerMessage>(&mut stream)? {
        ServerMessage::HelloAck(ack) if ack.protocol_version == PROTOCOL_VERSION => {}
        message => bail!("unexpected handshake response: {message:?}"),
    }
    write_frame(&mut stream, &ClientMessage::PresentSurface { surface })?;
    loop {
        let response: ServerMessage = read_frame(&mut stream)?;
        println!("{}", serde_json::to_string_pretty(&response)?);
        match response {
            ServerMessage::SurfaceReady { .. } if wait_for_outcome => continue,
            ServerMessage::SurfaceReady { .. } => break,
            ServerMessage::SurfaceResult(_)
            | ServerMessage::SurfaceDismissed { .. }
            | ServerMessage::Error(_) => break,
            ServerMessage::HelloAck(_) => bail!("unexpected duplicate handshake"),
        }
    }
    Ok(())
}

fn default_socket() -> PathBuf {
    let uid = unsafe { libc::geteuid() };
    let directory = std::env::var_os("XDG_RUNTIME_DIR")
        .map(|path| PathBuf::from(path).join("promptus"))
        .unwrap_or_else(|| PathBuf::from(format!("/tmp/promptus-{uid}")));
    directory.join("promptusd.sock")
}
