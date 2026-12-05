use std::io;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use muxy_client::{Client, ClientError};
use muxy_core::files::FileId;
use muxy_ui::tr;

pub(crate) fn ensure_server_running(socket: &Path) -> Result<Client, ClientError> {
    muxy_client::local::ensure_running_hosted(socket, &server_executable()?)
}

pub(crate) fn reconnect_after_update(
    socket: &Path,
    previous_instance: u64,
) -> Result<Client, ClientError> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let result = ensure_server_running(socket);
        match result {
            Ok(client) if client.server_info().instance != previous_instance => return Ok(client),
            Ok(_) if Instant::now() >= deadline => return Err(ClientError::Timeout),
            Ok(_) => {}
            Err(error) if Instant::now() < deadline && retryable_restart(&error) => {}
            Err(error) => return Err(error),
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn retryable_restart(error: &ClientError) -> bool {
    matches!(error, ClientError::Disconnected | ClientError::Timeout)
        || matches!(error, ClientError::Io(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused | io::ErrorKind::TimedOut))
}

pub(crate) use muxy_client::local::server_executable;

pub(crate) fn stop_server(client: &Client, socket: &Path) -> Result<(), ClientError> {
    let identity = FileId::of_link(socket)?;
    client.stop_server()?;
    wait_stopped(socket, identity)
}

fn wait_stopped(socket: &Path, identity: FileId) -> Result<(), ClientError> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match FileId::of_link(socket) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
            Ok(current) if current != identity => return Ok(()),
            Ok(_) => {}
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                tr!("Server has not finished stopping. Use Connect after shutdown completes.")
                    .to_string(),
            )
            .into());
        }
        thread::sleep(Duration::from_millis(25));
    }
}

pub(crate) fn newer_build(running: &str) -> bool {
    muxy_core::release::is_newer(env!("CARGO_PKG_VERSION"), running)
}

pub(crate) use muxy_client::local::read_build_info;
