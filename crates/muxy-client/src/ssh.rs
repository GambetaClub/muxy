use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::str::FromStr;
use std::time::Duration;

use muxy_protocol::transport::ChildStream;

use crate::bridge::{self, BridgeExit, Start};
use crate::{Client, ClientError, ErrorTail, RemoteReason};

const CONNECT_AND_START_TIMEOUT: Duration = Duration::from_secs(20);
const EXIT_TIMEOUT: Duration = Duration::from_secs(1);
const OPTIONS: [&str; 7] = [
    "BatchMode=yes",
    "ConnectTimeout=10",
    "ServerAliveInterval=15",
    "ServerAliveCountMax=3",
    "ControlMaster=no",
    "RemoteCommand=none",
    "ClearAllForwardings=yes",
];

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct SshTarget {
    destination: String,
}

impl SshTarget {
    pub fn new(destination: &str) -> io::Result<Self> {
        let invalid = |message| Err(io::Error::new(io::ErrorKind::InvalidInput, message));
        if destination.is_empty() {
            return invalid("SSH destination must not be empty");
        }
        if destination.starts_with('-') {
            return invalid("SSH destination must not start with -");
        }
        if destination
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
        {
            return invalid("SSH destination must not contain spaces or control characters");
        }
        Ok(Self {
            destination: destination.into(),
        })
    }

    pub fn destination(&self) -> &str {
        &self.destination
    }

    pub fn command(&self, remote: &str) -> io::Result<Command> {
        let mut command = Command::new(program(std::env::var_os("MUXY_SSH"))?);
        command.arg("-T");
        for option in OPTIONS {
            command.args(["-o", option]);
        }
        command.args(["--", &self.destination, remote]);
        Ok(command)
    }
}

impl FromStr for SshTarget {
    type Err = io::Error;

    fn from_str(destination: &str) -> io::Result<Self> {
        Self::new(destination)
    }
}

impl fmt::Display for SshTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.destination)
    }
}

fn program(environment: Option<OsString>) -> io::Result<PathBuf> {
    match environment {
        Some(program) if program.is_empty() => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "MUXY_SSH must not be empty",
        )),
        Some(program) => Ok(program.into()),
        None => Ok("ssh".into()),
    }
}

impl Client {
    pub fn connect_ssh(target: &SshTarget, start: Start) -> Result<Self, ClientError> {
        let mut command = target.command(bridge::command(start))?;
        let program = PathBuf::from(command.get_program());
        command.stderr(Stdio::piped());
        let mut stream = ChildStream::spawn(command).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                ClientError::Remote {
                    reason: RemoteReason::SshMissing,
                    destination: target.destination.clone(),
                    detail: program.display().to_string(),
                }
            } else {
                io::Error::new(
                    error.kind(),
                    format!("could not run {}: {error}", program.display()),
                )
                .into()
            }
        })?;
        let stderr = ErrorTail::drain(stream.take_stderr())?;
        let process = stream.process();
        Self::connect_bridge(
            Box::new(stream),
            &target.destination,
            CONNECT_AND_START_TIMEOUT,
            || BridgeExit {
                status: process
                    .wait_timeout(EXIT_TIMEOUT)
                    .ok()
                    .flatten()
                    .and_then(|status| status.code()),
                stderr: stderr.wait(EXIT_TIMEOUT).stderr,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destinations_that_ssh_could_misread_are_refused() {
        for accepted in [
            "box",
            "dev@box",
            "dev@10.0.0.4",
            "ssh://dev@box.example.com:2222",
            "dev@[::1]",
        ] {
            assert!(SshTarget::new(accepted).is_ok(), "{accepted}");
        }
        for refused in [
            "",
            "-oProxyCommand=evil",
            "-",
            "my box",
            "box\n",
            "box\t",
            "box\u{0}",
            "\u{7}box",
            "box\u{a0}",
        ] {
            let error = SshTarget::new(refused).err();
            assert_eq!(
                error.map(|error| error.kind()),
                Some(io::ErrorKind::InvalidInput),
                "{refused:?}"
            );
        }
        assert_eq!(
            "dev@box"
                .parse::<SshTarget>()
                .map(|target| target.to_string())
                .ok(),
            Some("dev@box".into())
        );
    }
}
