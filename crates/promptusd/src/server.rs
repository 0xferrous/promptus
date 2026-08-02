use std::{
    fs, io,
    os::fd::AsRawFd,
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

use anyhow::{Context, Result};
use async_channel::Sender;
use promptus_core::{
    CORE_CATALOG, ClientMessage, ErrorCode, HelloAck, Limits, PROTOCOL_VERSION, ProtocolError,
    RendererFeatures, ServerMessage, validate_surface,
    wire::{read_frame, write_frame},
};

pub struct UiCommand {
    pub message: ClientMessage,
    pub responses: mpsc::Sender<ServerMessage>,
}

pub fn spawn(socket_path: PathBuf, ui: Sender<UiCommand>) -> Result<thread::JoinHandle<()>> {
    prepare_socket(&socket_path)?;
    let listener = UnixListener::bind(&socket_path)
        .with_context(|| format!("bind {}", socket_path.display()))?;
    fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))?;

    let handle = thread::Builder::new()
        .name("promptus-socket".into())
        .spawn(move || {
            for connection in listener.incoming() {
                match connection {
                    Ok(stream) => {
                        let ui = ui.clone();
                        thread::spawn(move || {
                            if let Err(error) = serve_connection(stream, ui) {
                                eprintln!("promptusd: connection failed: {error:#}");
                            }
                        });
                    }
                    Err(error) => eprintln!("promptusd: accept failed: {error}"),
                }
            }
        })?;
    Ok(handle)
}

fn prepare_socket(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
        let metadata = fs::metadata(parent)?;
        if metadata.permissions().mode() & 0o077 != 0 {
            anyhow::bail!(
                "socket directory {} is accessible by group or others",
                parent.display()
            );
        }
        if metadata.uid() != unsafe { libc::geteuid() } {
            anyhow::bail!(
                "socket directory {} is not owned by this user",
                parent.display()
            );
        }
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_socket() => fs::remove_file(path)?,
        Ok(_) => anyhow::bail!("refusing to replace non-socket path {}", path.display()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn serve_connection(mut stream: UnixStream, ui: Sender<UiCommand>) -> Result<()> {
    verify_peer(&stream)?;
    let mut handshaken = false;
    loop {
        let message = match read_frame::<ClientMessage>(&mut stream) {
            Ok(message) => message,
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error.into()),
        };

        match message {
            ClientMessage::Hello(hello) => {
                if !hello.protocol_versions.contains(&PROTOCOL_VERSION) {
                    write_frame(
                        &mut stream,
                        &ServerMessage::Error(ProtocolError {
                            code: ErrorCode::UnsupportedVersion,
                            message: "no mutually supported protocol version".into(),
                            surface_id: None,
                        }),
                    )?;
                    return Ok(());
                }
                write_frame(
                    &mut stream,
                    &ServerMessage::HelloAck(HelloAck {
                        protocol_version: PROTOCOL_VERSION,
                        catalog_ids: vec![CORE_CATALOG.into()],
                        features: RendererFeatures {
                            layer_shell: std::env::var_os("WAYLAND_DISPLAY").is_some(),
                            normal_windows: true,
                            immutable_interactions: true,
                            mutable_status: true,
                            opaque_resource_handles: true,
                        },
                    }),
                )?;
                handshaken = true;
            }
            ClientMessage::PresentSurface { surface } => {
                if !handshaken {
                    write_frame(
                        &mut stream,
                        &ServerMessage::Error(ProtocolError {
                            code: ErrorCode::UnsupportedVersion,
                            message: "hello is required before presenting a surface".into(),
                            surface_id: Some(surface.surface_id.clone()),
                        }),
                    )?;
                    continue;
                }
                if let Err(errors) = validate_surface(&surface, &Limits::default()) {
                    write_frame(
                        &mut stream,
                        &ServerMessage::Error(ProtocolError {
                            code: ErrorCode::InvalidDocument,
                            message: errors
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join("; "),
                            surface_id: Some(surface.surface_id.clone()),
                        }),
                    )?;
                    continue;
                }
                let wait = surface.mode == promptus_core::SurfaceMode::ImmutableInteraction;
                dispatch_and_forward(
                    &mut stream,
                    &ui,
                    ClientMessage::PresentSurface { surface },
                    wait,
                )?;
            }
            ClientMessage::DismissSurface { surface_id, reason } => {
                if !handshaken {
                    continue;
                }
                dispatch_and_forward(
                    &mut stream,
                    &ui,
                    ClientMessage::DismissSurface { surface_id, reason },
                    false,
                )?;
            }
        }
    }
}

fn dispatch_and_forward(
    stream: &mut UnixStream,
    ui: &Sender<UiCommand>,
    message: ClientMessage,
    wait_for_terminal: bool,
) -> Result<()> {
    let (tx, rx) = mpsc::channel();
    ui.send_blocking(UiCommand {
        message,
        responses: tx,
    })
    .context("UI event loop stopped")?;
    loop {
        let response = rx.recv().context("UI dropped response channel")?;
        let terminal = matches!(
            response,
            ServerMessage::SurfaceResult(_)
                | ServerMessage::SurfaceDismissed { .. }
                | ServerMessage::Error(_)
        );
        write_frame(stream, &response)?;
        if terminal
            || (!wait_for_terminal && matches!(response, ServerMessage::SurfaceReady { .. }))
        {
            return Ok(());
        }
    }
}

#[cfg(target_os = "linux")]
fn verify_peer(stream: &UnixStream) -> Result<()> {
    let mut credentials: libc::ucred = unsafe { std::mem::zeroed() };
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut credentials as *mut libc::ucred).cast(),
            &mut length,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error().into());
    }
    let own_uid = unsafe { libc::geteuid() };
    if credentials.uid != own_uid {
        anyhow::bail!(
            "rejected peer uid {} (daemon uid {})",
            credentials.uid,
            own_uid
        );
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn verify_peer(_stream: &UnixStream) -> Result<()> {
    Ok(())
}
